//! Add-ons: small packages, written by anybody, that find works for Discover. What a package says
//! about itself is its [`manifest`]; [`package`] reads and writes the file it comes in. Code runs
//! in a closed box of its own (`prism_addon_box`) and has only what [`run`] does for it; what it
//! asks of the internet goes through [`net`].

pub mod list;
pub mod manifest;
pub(crate) mod net;
pub mod package;
mod pictures;
mod run;
mod screen;
mod share;
#[cfg(test)]
pub(crate) mod tests;
pub(crate) mod works;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail, ensure};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use crate::db::Db;
use crate::hub::{BUSY, CLOSED, DRAFTS, MISSING, NO_DRAFT, SILENT};
use crate::manager::Core;
use crate::model::now_ms;
use manifest::{Manifest, ScreenPart, SettingPart, SettingSort, Texts};
use package::{Body, MAX_PACKAGE, Package};
pub use pictures::Picture;
pub use screen::{Item, Part};
pub use share::SourceCard;

/// The package, or what it says about itself, is wrong; the reason follows.
pub const BAD: &str = "addon-bad";
/// It asked for a site its card doesn't name; the site follows.
pub const SITE: &str = "addon-site";
/// It needs a newer ADM.
pub const NEWER: &str = "addon-newer";
/// It has code, and this system has no lock for the box.
pub const SYSTEM: &str = "addon-system";
/// Its box ended in the middle, or a newer search took its place.
pub const STOPPED: &str = "addon-stopped";
pub const SLOW: &str = "addon-slow";
/// The source to pack has programs, which add-ons don't offer.
pub const PROGRAMS: &str = "addon-programs";
/// The source to pack has something like a key in it.
pub const SECRET: &str = "addon-secret";
/// Its code threw an error; what it says and where follow.
pub const FAILED: &str = "addon-failed";
/// A setting can't have this value; its name follows.
pub const VALUE: &str = "addon-value";
/// It is off, or not there any more.
pub const OFF: &str = "addon-off";

/// Whether a link is an add-on's package, which is shown instead of downloaded.
pub(crate) fn is_addon_link(url: &str) -> bool {
    Url::parse(url).is_ok_and(|u| {
        u.scheme() == "https"
            && u.path()
                .to_ascii_lowercase()
                .ends_with(&format!(".{ENDING}"))
    })
}

/// Where an add-on came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "from", rename_all = "camelCase")]
pub enum Origin {
    Link {
        url: String,
    },
    File,
    /// The community's list.
    List,
    /// One that is being written; it is read again whenever it changes.
    Folder {
        path: PathBuf,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddonInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub home: String,
    pub license: String,
    pub about: Texts,
    pub hosts: Vec<String>,
    pub kinds: Vec<String>,
    /// It has code of its own, not only a recipe.
    pub coded: bool,
    pub on: bool,
    pub origin: Origin,
    pub icon: bool,
    /// Its own pages.
    pub screens: Vec<ScreenPart>,
    pub settings: Vec<SettingInfo>,
    /// Its box is open now.
    pub runs: bool,
    /// Why it didn't work the last time, or nothing.
    pub trouble: String,
    /// The newer version there is where it came from.
    pub update: Option<String>,
    /// Why it was found to be harmful; it stays off then.
    pub blocked: Option<Texts>,
}

/// A setting and what was chosen. Of a secret the windows only learn whether there is one.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingInfo {
    #[serde(flatten)]
    pub part: SettingPart,
    pub value: Value,
}

/// A package that was read but not installed yet.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddonOffer {
    pub draft: String,
    pub addon: AddonInfo,
    pub replaces: Option<Replaces>,
    /// Somebody of the community has looked at this very package.
    pub looked_at: bool,
}

/// The installed add-on whose place it would take.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Replaces {
    pub name: String,
    pub author: String,
    pub version: String,
    pub origin: Origin,
    /// Whether both are known to come from the same place. If not, what the installed one has
    /// stored is deleted.
    pub same_place: bool,
    /// Sites the installed one doesn't ask.
    pub new_hosts: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogLine {
    pub at: i64,
    /// "log", "request" or "error".
    pub kind: String,
    pub text: String,
}

/// What is kept of an installed add-on.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Record {
    manifest: Manifest,
    sha256: String,
    origin: Origin,
    on: bool,
    coded: bool,
    icon: bool,
    /// What the user chose; what is missing is as usual.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    settings: BTreeMap<String, Value>,
}

impl Record {
    fn new(package: &Package, origin: Origin, on: bool) -> Record {
        Record {
            manifest: package.manifest.clone(),
            sha256: package.sha256.clone(),
            origin,
            on,
            coded: matches!(package.body, Body::Code(_)),
            icon: package.icon.is_some(),
            settings: BTreeMap::new(),
        }
    }

    /// Takes over what was chosen for an older version, as far as it still fits.
    fn choose_as(&mut self, old: &Record) {
        for s in &self.manifest.settings {
            let same = |o: &&SettingPart| o.id == s.id && o.sort == s.sort;
            // Another kind of field may show what was a secret.
            if let Some(v) = old.settings.get(&s.id)
                && old.manifest.settings.iter().any(|o| same(&o))
                && s.takes(v)
            {
                self.settings.insert(s.id.clone(), v.clone());
            }
        }
    }

    /// Every setting with its value.
    fn chosen(&self) -> BTreeMap<String, Value> {
        let value = |s: &SettingPart| self.settings.get(&s.id).cloned();
        let all = self.manifest.settings.iter();
        all.map(|s| (s.id.clone(), value(s).unwrap_or_else(|| s.usual())))
            .collect()
    }

    /// Takes the secrets out of a text for people.
    fn without_secrets(&self, mut text: String) -> String {
        for s in &self.manifest.settings {
            if s.sort == SettingSort::Secret
                && let Some(Value::String(v)) = self.settings.get(&s.id)
                && v.chars().count() > 2
            {
                for way in ways_to_write(v) {
                    text = text.replace(&way, "•••");
                }
            }
        }
        text
    }

    fn file(&self) -> String {
        format!("pkg-{}.{ENDING}", &self.sha256[..8])
    }

    fn info(&self) -> AddonInfo {
        let mut chosen = self.chosen();
        let m = self.manifest.clone();
        let settings = m.settings.into_iter().map(|part| {
            let value = chosen.remove(&part.id).unwrap_or_default();
            let value = match part.sort {
                SettingSort::Secret => (value != "").into(),
                _ => value,
            };
            SettingInfo { part, value }
        });
        AddonInfo {
            settings: settings.collect(),
            screens: m.screens,
            id: m.id,
            name: m.name.trim().into(),
            version: m.version,
            author: m.author,
            home: m.home,
            license: m.license,
            about: m.about,
            hosts: m.hosts,
            kinds: m.source.map(|s| s.kinds).unwrap_or_default(),
            coded: self.coded,
            on: self.on,
            origin: self.origin.clone(),
            icon: self.icon,
            runs: false,
            trouble: String::new(),
            update: None,
            blocked: None,
        }
    }
}

struct Draft {
    id: String,
    package: Package,
    /// The file; nothing for a folder, which stays where it is.
    bytes: Option<Vec<u8>>,
    origin: Origin,
}

struct Installed {
    record: Record,
    /// Read when it is needed for the first time; with the state of its folder, if it is in one.
    package: Option<(Arc<Package>, String)>,
}

impl Installed {
    /// Keeps a package that was read, if it is still the installed one.
    fn remember(&mut self, package: &Arc<Package>) {
        if package.sha256 == self.record.sha256 {
            self.package = Some((package.clone(), String::new()));
        }
    }

    /// Its folder was read anew.
    fn renew(&mut self, package: &Arc<Package>, state: String) {
        let old = &self.record;
        let mut new = Record::new(package, old.origin.clone(), old.on);
        new.choose_as(old);
        self.record = new;
        self.package = Some((package.clone(), state));
    }
}

#[derive(Default)]
struct State {
    installed: Vec<Installed>,
    drafts: Vec<Draft>,
    live: HashMap<String, Arc<run::Live>>,
    trouble: HashMap<String, String>,
    log: HashMap<String, VecDeque<LogLine>>,
    pictures: pictures::Shown,
}

impl State {
    fn find(&mut self, id: &str) -> Option<&mut Installed> {
        self.installed
            .iter_mut()
            .find(|i| i.record.manifest.id == id)
    }

    /// Ends the box of an add-on and whatever it is doing.
    fn end(&mut self, id: &str) {
        if let Some(live) = self.live.remove(id) {
            live.stop_calls();
        }
    }
}

#[cfg(test)]
fn info_of(manifest: Manifest) -> AddonInfo {
    Record {
        manifest,
        sha256: String::new(),
        origin: Origin::File,
        on: true,
        coded: true,
        icon: false,
        settings: BTreeMap::new(),
    }
    .info()
}

/// The database's name for the list of installed add-ons.
const INSTALLED: &str = "addons";
const ENDING: &str = "admaddon";
const STORE: &str = "store.json";
/// The store of one whose place was taken, until that is sure.
const OLD_STORE: &str = "store.old";
const MAX_LOG: usize = 200;
/// Letters in one line of the log.
const MAX_LOG_LINE: usize = 2000;

pub(crate) struct Addons {
    dir: PathBuf,
    state: Mutex<State>,
    /// The language of the windows.
    lang: Mutex<String>,
    /// Held while the store of an add-on is read or written. Never wait for `state` with it.
    store: Mutex<()>,
    /// The list of installed add-ons is there but couldn't be read; it must not be written over.
    unread: bool,
    list: Mutex<Arc<list::List>>,
    /// Where the community's list is, if there is one.
    list_url: Mutex<Option<String>>,
    looked: Mutex<list::Looked>,
    /// Whether a good list was read since the start.
    list_read: std::sync::atomic::AtomicBool,
    /// Until when the list isn't asked for by itself, after a failure.
    list_rests: std::sync::atomic::AtomicI64,
    /// Held while the list is asked for: one at a time.
    list_asked: tokio::sync::Mutex<()>,
    #[cfg(test)]
    pub wire: Mutex<Option<Arc<dyn net::Wire>>>,
    #[cfg(test)]
    pub no_lock: std::sync::atomic::AtomicBool,
}

impl Addons {
    pub fn load(db: &Db, data_dir: &Path) -> Addons {
        let dir = data_dir.join("addons");
        let records = db.get_setting(INSTALLED).map_err(anyhow::Error::from);
        let records = records.and_then(|t| match t {
            Some(t) => Ok(serde_json::from_str::<Vec<Record>>(&t)?),
            None => Ok(Vec::new()),
        });
        match &records {
            Ok(r) => tidy_up(&dir, r),
            // Written by a newer ADM, or the database is ill: nothing of it is thrown away.
            Err(e) => tracing::warn!("the list of add-ons can't be read: {e}"),
        }
        let unread = records.is_err();
        let installed = records.unwrap_or_default().into_iter();
        let installed = installed.map(|record| Installed {
            record,
            package: None,
        });
        let addons = Addons {
            dir,
            state: Mutex::new(State {
                installed: installed.collect(),
                ..Default::default()
            }),
            lang: Mutex::new("en".into()),
            store: Mutex::default(),
            unread,
            list: Mutex::default(),
            list_url: Mutex::new(list::address()),
            looked: Mutex::new(list::looked(db)),
            list_read: Default::default(),
            list_rests: Default::default(),
            list_asked: Default::default(),
            #[cfg(test)]
            wire: Mutex::default(),
            #[cfg(test)]
            no_lock: Default::default(),
        };
        addons.load_list();
        addons
    }

    fn can_lock(&self) -> bool {
        #[cfg(test)]
        return !self.no_lock.load(std::sync::atomic::Ordering::SeqCst);
        #[cfg(not(test))]
        prism_addon_box::lock::can_lock()
    }

    /// An error without the secrets of the add-on it is of.
    fn for_people(&self, id: &str, e: anyhow::Error) -> anyhow::Error {
        let told = e.to_string();
        let clean = match self.state.lock().find(id) {
            Some(i) => i.record.without_secrets(told.clone()),
            None => return e,
        };
        if clean == told { e } else { anyhow!(clean) }
    }

    fn note(&self, id: &str, kind: &str, text: String) {
        let mut st = self.state.lock();
        let Some(i) = st.find(id) else {
            return;
        };
        let text = i.record.without_secrets(text);
        let log = st.log.entry(id.into()).or_default();
        if log.len() >= MAX_LOG {
            log.pop_front();
        }
        // The end stays: it says how a request went.
        let long = text.chars().count().saturating_sub(MAX_LOG_LINE);
        let text = if long > 0 {
            let half = MAX_LOG_LINE / 2;
            let start: String = text.chars().take(half).collect();
            let end: String = text.chars().skip(half + long).collect();
            format!("{start}…{end}")
        } else {
            text
        };
        log.push_back(LogLine {
            at: now_ms(),
            kind: kind.into(),
            text,
        });
    }
}

/// A text and what becomes of it in addresses, the longest first.
fn ways_to_write(s: &str) -> Vec<String> {
    use percent_encoding::{AsciiSet, CONTROLS, NON_ALPHANUMERIC, utf8_percent_encode};
    // As `encodeURIComponent` does it, and as an address is tidied.
    const PART: &AsciiSet = &NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'_')
        .remove(b'.')
        .remove(b'!')
        .remove(b'~')
        .remove(b'*')
        .remove(b'\'')
        .remove(b'(')
        .remove(b')');
    const QUERY: &AsciiSet = &CONTROLS.add(b' ').add(b'"').add(b'#').add(b'<').add(b'>');
    const PATH: &AsciiSet = &QUERY.add(b'?').add(b'`').add(b'{').add(b'}').add(b'^');
    let mut ways = vec![s.to_string()];
    ways.push(url::form_urlencoded::byte_serialize(s.as_bytes()).collect());
    const PART_QUOTED: &AsciiSet = &PART.add(b'\'');
    const QUERY_QUOTED: &AsciiSet = &QUERY.add(b'\'');
    for set in [PART, PART_QUOTED, QUERY, QUERY_QUOTED, PATH] {
        ways.push(utf8_percent_encode(s, set).to_string());
    }
    ways.sort_by_key(|w| std::cmp::Reverse(w.len()));
    ways.dedup();
    ways
}

/// Whether two packages are known to come from the same place. Two files may come from anybody.
fn same_place(a: &Origin, b: &Origin) -> bool {
    a == b && *a != Origin::File
}

/// Removes what an installation or a removal that didn't come to its end left behind.
fn tidy_up(dir: &Path, records: &[Record]) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().into_string().unwrap_or_default();
        match records.iter().find(|r| r.manifest.id == name) {
            Some(r) => keep_only(&entry.path(), r),
            None => drop(std::fs::remove_dir_all(entry.path())),
        }
    }
}

/// Removes the older packages of an add-on.
fn keep_only(dir: &Path, r: &Record) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        if name != r.file().as_str() && name != STORE {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Writes a file so that it is there as a whole or not at all; with `sure`, after a power cut too.
fn write_whole(path: &Path, bytes: &[u8], sure: bool) -> Result<()> {
    use std::io::Write;
    let mut part = path.as_os_str().to_os_string();
    part.push(".part");
    let mut f = std::fs::File::create(&part)?;
    f.write_all(bytes)?;
    if sure {
        f.sync_all()?;
    }
    drop(f);
    std::fs::rename(&part, path)?;
    Ok(())
}

impl Core {
    fn keep_addons(&self, st: &State) -> Result<()> {
        if self.0.addons.unread {
            bail!(NEWER);
        }
        let all: Vec<&Record> = st.installed.iter().map(|i| &i.record).collect();
        let text = serde_json::to_string(&all)?;
        Ok(self.0.db.set_setting(INSTALLED, &text)?)
    }

    pub fn addons(&self) -> Vec<AddonInfo> {
        let st = self.0.addons.state.lock();
        let info = |i: &Installed| {
            let mut info = i.record.info();
            info.runs = st.live.get(&info.id).is_some_and(|l| l.runs());
            info.trouble = st.trouble.get(&info.id).cloned().unwrap_or_default();
            info.update = self.0.addons.newer(&i.record);
            info.blocked = self.0.addons.why_blocked(&i.record);
            info
        };
        st.installed.iter().map(info).collect()
    }

    /// Reads the package at an address, to show what it is before it is installed.
    pub async fn addon_offer_link(&self, url: &str) -> Result<AddonOffer> {
        let at = Url::parse(url.trim())
            .ok()
            .filter(crate::hub::recipe::open_address)
            .ok_or_else(|| anyhow!("{BAD}: not an https address"))?;
        let bytes = self.addon_load(at.clone()).await?;
        self.addon_offer(bytes, Origin::Link { url: at.into() })
    }

    /// Downloads a package.
    async fn addon_load(&self, at: Url) -> Result<Vec<u8>> {
        let ask = net::Ask::get(at, MAX_PACKAGE);
        let reply = self.addon_fetch(net::Sites::Open, ask).await;
        let reply = reply.map_err(|e| match e.to_string() {
            e if e.starts_with("the answer is larger") => anyhow!("{BAD}: larger than 2 MB"),
            _ => e,
        })?;
        match reply.status {
            200..=299 => {}
            s => bail!(refusal(s).unwrap_or(if matches!(s, 404 | 410) {
                MISSING
            } else {
                SILENT
            })),
        }
        Ok(reply.body)
    }

    pub fn addon_offer_file(&self, path: &Path) -> Result<AddonOffer> {
        let bytes = read_package(path)?;
        self.addon_offer(bytes, Origin::File)
    }

    /// Offers the folder somebody writes an add-on in.
    pub fn addon_offer_folder(&self, path: &Path) -> Result<AddonOffer> {
        let package = package::read_folder(path)?;
        let path = path.to_path_buf();
        self.addon_draft(package, None, Origin::Folder { path })
    }

    fn addon_offer(&self, bytes: Vec<u8>, origin: Origin) -> Result<AddonOffer> {
        self.addon_draft(package::read(&bytes)?, Some(bytes), origin)
    }

    fn addon_draft(
        &self,
        package: Package,
        bytes: Option<Vec<u8>>,
        origin: Origin,
    ) -> Result<AddonOffer> {
        let new = Record::new(&package, origin.clone(), true);
        if new.coded && !self.0.addons.can_lock() {
            bail!(SYSTEM);
        }
        ensure!(self.0.addons.why_blocked(&new).is_none(), list::BLOCKED);
        let mut st = self.0.addons.state.lock();
        let looked_at = origin == Origin::List;
        let replaces = st.find(&new.manifest.id).map(|i| {
            let old = &i.record;
            let hosts = new.manifest.hosts.iter();
            Replaces {
                name: old.manifest.name.trim().into(),
                author: old.manifest.author.clone(),
                version: old.manifest.version.clone(),
                origin: old.origin.clone(),
                same_place: same_place(&old.origin, &origin),
                new_hosts: hosts
                    .filter(|h| !old.manifest.hosts.contains(h))
                    .cloned()
                    .collect(),
            }
        });
        let id = uuid::Uuid::new_v4().to_string();
        if st.drafts.len() >= DRAFTS {
            st.drafts.remove(0);
        }
        st.drafts.push(Draft {
            id: id.clone(),
            package,
            bytes,
            origin,
        });
        Ok(AddonOffer {
            draft: id,
            addon: new.info(),
            replaces,
            looked_at,
        })
    }

    /// Installs what was offered. Only the draft's name comes from outside.
    pub fn addon_install(&self, draft: &str) -> Result<AddonInfo> {
        let addons = &self.0.addons;
        let mut st = addons.state.lock();
        let at = st.drafts.iter().position(|d| d.id == draft);
        let d = &st.drafts[at.ok_or_else(|| anyhow!(NO_DRAFT))?];
        let mut record = Record::new(&d.package, d.origin.clone(), true);
        // The list may have come after the offer.
        ensure!(addons.why_blocked(&record).is_none(), list::BLOCKED);
        let id = record.manifest.id.clone();
        let dir = addons.dir.join(&id);
        std::fs::create_dir_all(&dir)?;
        if let Some(bytes) = &d.bytes {
            write_whole(&dir.join(record.file()), bytes, true)?;
        }
        // Somebody else's add-on may have the same id: it doesn't get what this one has stored.
        let old = st.find(&id).map(|i| i.record.clone());
        let others = match &old {
            Some(old) if same_place(&old.origin, &record.origin) => {
                record.choose_as(old);
                // One the user had switched off stays off; a harmful one was switched off for them.
                record.on = old.on || addons.why_blocked(old).is_some();
                false
            }
            old => old.is_some(),
        };
        if others {
            st.end(&id);
        }
        let _writing = addons.store.lock();
        let (store, aside) = (dir.join(STORE), dir.join(OLD_STORE));
        if others && let Err(e) = std::fs::rename(&store, &aside) {
            ensure!(e.kind() == std::io::ErrorKind::NotFound, e);
        }
        // The older one is the installed one until the list says otherwise.
        let new = Installed {
            record: record.clone(),
            package: None,
        };
        let old = match st.find(&id) {
            Some(i) => Some(std::mem::replace(i, new)),
            None => {
                st.installed.push(new);
                None
            }
        };
        if let Err(e) = self.keep_addons(&st) {
            match old {
                Some(old) => *st.find(&id).expect("put there above") = old,
                None => drop(st.installed.pop()),
            }
            if others {
                let _ = std::fs::rename(&aside, &store);
            }
            return Err(e);
        }
        st.end(&id);
        st.trouble.remove(&id);
        st.drafts.retain(|d| d.id != draft);
        // The older package stays until the next start: after a power cut the list may still name
        // it. What another one stored doesn't.
        let _ = std::fs::remove_file(&aside);
        Ok(record.info())
    }

    /// Switches a whole add-on off or on. While it is off, none of its code runs.
    pub fn addon_set(&self, id: &str, on: bool) -> Result<()> {
        let mut st = self.0.addons.state.lock();
        let record = &mut st.find(id).context(OFF)?.record;
        ensure!(
            !on || self.0.addons.why_blocked(record).is_none(),
            list::BLOCKED
        );
        record.on = on;
        if !on {
            st.end(id);
        }
        self.keep_addons(&st)
    }

    /// Keeps what the user chose for an add-on. What isn't named stays as it is.
    pub fn addon_configure(&self, id: &str, values: BTreeMap<String, Value>) -> Result<()> {
        let mut st = self.0.addons.state.lock();
        let i = st.find(id).context(OFF)?;
        let parts = &i.record.manifest.settings;
        for (name, value) in &values {
            let part = parts.iter().find(|p| p.id == *name);
            ensure!(part.is_some_and(|p| p.takes(value)), "{VALUE}: {name}");
        }
        let old = i.record.settings.clone();
        i.record.settings.extend(values);
        if let Err(e) = self.keep_addons(&st) {
            st.find(id).expect("found above").record.settings = old;
            return Err(e);
        }
        Ok(())
    }

    /// Removes an add-on and what it has stored. Files that were downloaded stay.
    pub fn addon_remove(&self, id: &str) -> Result<()> {
        // Installed again one day, it is searched again.
        let as_source = format!("{}{id}", works::PREFIX);
        if self.settings().hub.off.contains(&as_source) {
            self.hub_set_source(&as_source, true)?;
        }
        {
            let mut st = self.0.addons.state.lock();
            st.find(id).context(OFF)?;
            st.installed.retain(|i| i.record.manifest.id != id);
            st.end(id);
            st.trouble.remove(id);
            st.log.remove(id);
            self.keep_addons(&st)?;
        }
        let _writing = self.0.addons.store.lock();
        match std::fs::remove_dir_all(self.0.addons.dir.join(id)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    /// Says something about an answer in the add-on's log.
    pub(crate) fn addon_note(&self, id: &str, line: String) {
        self.0.addons.note(id, "log", line);
    }

    /// The language of the windows, which add-ons are told.
    pub fn addon_language(&self, code: &str) {
        *self.0.addons.lang.lock() = code.into();
    }

    /// What an add-on said and asked for lately.
    pub fn addon_log(&self, id: &str) -> Vec<LogLine> {
        let st = self.0.addons.state.lock();
        st.log.get(id).into_iter().flatten().cloned().collect()
    }

    /// The package of an add-on that is on.
    pub(crate) fn addon_package(&self, id: &str) -> Result<Arc<Package>> {
        self.addon_read(id, true)
    }

    /// The same; one that is off too, unless it is to be used.
    fn addon_read(&self, id: &str, to_use: bool) -> Result<Arc<Package>> {
        let addons = &self.0.addons;
        let (record, known) = {
            let mut st = addons.state.lock();
            let i = st
                .find(id)
                .filter(|i| i.record.on || !to_use)
                .context(OFF)?;
            (i.record.clone(), i.package.clone())
        };
        let Origin::Folder { path } = &record.origin else {
            if let Some((p, _)) = known {
                return Ok(p);
            }
            let bytes = read_package(&addons.dir.join(id).join(record.file()))?;
            let package = package::read(&bytes)?;
            if package.sha256 != record.sha256 {
                bail!("{BAD}: the package was changed after it was installed");
            }
            let package = Arc::new(package);
            if let Some(i) = addons.state.lock().find(id) {
                i.remember(&package);
            }
            return Ok(package);
        };
        let state = package::folder_state(path)?;
        if let Some((p, s)) = known
            && s == state
        {
            return Ok(p);
        }
        let package = Arc::new(package::read_folder(path)?);
        if package.manifest.id != id {
            bail!("{BAD}: the folder has another add-on now");
        }
        if matches!(package.body, Body::Code(_)) && !addons.can_lock() {
            bail!(SYSTEM);
        }
        let mut st = addons.state.lock();
        // By now another one may have been installed in its place.
        if let Some(i) = st.find(id).filter(|i| i.record.origin == record.origin) {
            i.renew(&package, state);
            let harmful = addons.why_blocked(&i.record).is_some();
            i.record.on &= !harmful;
            if harmful {
                st.end(id);
            }
            self.keep_addons(&st)?;
            ensure!(!harmful, list::BLOCKED);
        }
        Ok(package)
    }

    /// Asks one of an add-on's own sites, and says so in its log.
    pub(crate) async fn addon_ask(
        &self,
        id: &str,
        hosts: &[String],
        ask: net::Ask,
    ) -> Result<net::Reply> {
        let line = format!("{} {}", ask.method, ask.url);
        let reply = self.addon_fetch(net::Sites::Only(hosts), ask).await;
        let end = match &reply {
            Ok(r) => format!("{}, {}", r.status, run::size(r.body.len())),
            Err(e) => e.to_string(),
        };
        self.0.addons.note(id, "request", format!("{line} → {end}"));
        reply
    }

    /// Keeps how something an add-on did ended: in its log, and beside its name.
    pub(crate) fn addon_ended(&self, id: &str, error: Option<&anyhow::Error>) {
        if let Some(e) = error {
            let more = e.downcast_ref::<run::Limit>().map(|l| l.1);
            let more = more.map(|m| format!(" ({m})")).unwrap_or_default();
            self.0.addons.note(id, "error", format!("{e}{more}"));
        }
        let mut st = self.0.addons.state.lock();
        if let Some(i) = st.find(id) {
            let trouble = error.map(|e| e.to_string()).unwrap_or_default();
            let trouble = i.record.without_secrets(trouble);
            st.trouble.insert(id.into(), trouble);
        }
    }

    /// Asks the internet for an add-on, by the rules for add-ons.
    pub(crate) async fn addon_fetch(
        &self,
        sites: net::Sites<'_>,
        ask: net::Ask,
    ) -> Result<net::Reply> {
        #[cfg(test)]
        if let Some(wire) = { self.0.addons.wire.lock().clone() } {
            return net::fetch(&*wire, sites, ask, false).await;
        }
        let proxy = self.proxy_url_for(ask.url.as_str());
        let proxied = proxy.is_some();
        net::fetch(&net::Real { proxy }, sites, ask, proxied).await
    }
}

fn read_package(path: &Path) -> Result<Vec<u8>> {
    let read = || {
        let size = std::fs::metadata(path)?.len();
        if size > MAX_PACKAGE as u64 {
            bail!("larger than 2 MB");
        }
        Ok(std::fs::read(path)?)
    };
    read().map_err(|e| anyhow!("{BAD}: {e}"))
}

/// What a site's "no" is called.
pub(crate) fn refusal(status: u16) -> Option<&'static str> {
    match status {
        401 | 403 | 407 | 451 => Some(CLOSED),
        429 | 503 => Some(BUSY),
        _ => None,
    }
}
