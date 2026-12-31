//! The community's list: which add-ons somebody has looked at, where their packages are, and which
//! ones turned out to be harmful. One JSON file, asked for at most once a day; the request says
//! nothing about what is installed. The last good copy stays when the list can't be reached.

use std::sync::atomic::Ordering;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::manifest::{Manifest, Texts};
use super::*;
use crate::events::CoreEvent;

/// Where the list is: in ADM's own repository, as it is on `main` now. `ADM_ADDON_LIST` names
/// another address, to try a list before it is published.
const LIST_URL: &str =
    "https://raw.githubusercontent.com/alamaviinfo-cloud/ADM/main/community/list.json";
/// The version of the list this ADM knows.
const FORMAT: u64 = 1;
const MAX_LIST: usize = 4 * 1024 * 1024;
const MAX_ENTRIES: usize = 5000;
const DAY: i64 = 24 * 60 * 60 * 1000;
/// After a failure nothing is asked by itself for this long.
const REST: i64 = 6 * 60 * 60 * 1000;
/// The database's name for when updates were last looked for, and what was found.
const LOOKED: &str = "addonsLooked";
const FILE: &str = "addons-list.json";

/// Somebody found it to be harmful; the list says why.
pub const BLOCKED: &str = "addon-blocked";
/// The package isn't the one that was looked at.
pub const CHANGED: &str = "addon-changed";
/// It isn't on the list, or there is no list.
pub const UNLISTED: &str = "addon-unlisted";
/// There is no newer version where it came from any more.
pub const OLDER: &str = "addon-older";

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Entry {
    pub card: Manifest,
    pub url: Url,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq)]
struct Blocked {
    sha256: String,
    id: String,
    why: Texts,
}

#[derive(Debug, Default, PartialEq)]
pub(super) struct List {
    pub entries: Vec<Entry>,
    blocked: Vec<Blocked>,
}

/// An add-on of the list, for the window.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub home: String,
    pub about: Texts,
    pub hosts: Vec<String>,
    pub kinds: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Community {
    /// Whether there is a list at all.
    pub there: bool,
    pub addons: Vec<Listed>,
    /// Why the newest list couldn't be had, or nothing. What is shown then is the last good one.
    pub wrong: String,
}

/// When updates were last looked for, and the newer versions of those that came from a link.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Looked {
    at: i64,
    found: BTreeMap<String, Newer>,
}

/// A newer version, and the link it was seen at: by now the add-on may be from elsewhere.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Newer {
    url: String,
    version: String,
}

pub(super) fn address() -> Option<String> {
    let named = std::env::var("ADM_ADDON_LIST").ok();
    let named = named.map(|s| s.trim().to_string());
    // Tests bring lists of their own, and ask nobody for one.
    let own = (!cfg!(test)).then(|| LIST_URL.to_string());
    named.filter(|s| !s.is_empty()).or(own)
}

fn is_sum(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn text<'a>(v: &'a Value, name: &str) -> &'a str {
    v.get(name).and_then(Value::as_str).unwrap_or_default()
}

fn entry(v: &Value) -> Result<Entry> {
    let card = v.get("card").context("no card")?;
    let sha256 = text(v, "sha256").to_ascii_lowercase();
    ensure!(is_sum(&sha256), "sha256");
    let url = Url::parse(text(v, "url")).ok();
    let url = url.filter(crate::hub::recipe::open_address);
    Ok(Entry {
        card: Manifest::parse(&card.to_string())?,
        url: url.context("url: https, on the open internet")?,
        sha256,
    })
}

fn blocked(v: &Value) -> Result<Blocked> {
    let sha256 = text(v, "sha256").to_ascii_lowercase();
    let id = text(v, "id").to_string();
    ensure!(
        is_sum(&sha256) != !id.is_empty(),
        "either a sha256 or an id"
    );
    // It is blocked even if nobody can say why.
    let why = v.get("why").cloned().unwrap_or_default();
    let why = serde_json::from_value(why).unwrap_or_default();
    Ok(Blocked { sha256, id, why })
}

impl List {
    /// One wrong entry is left out; a file that isn't a list at all is an error.
    pub fn read(bytes: &[u8]) -> Result<List> {
        let v: Value = serde_json::from_slice(bytes).map_err(|_| anyhow!(SILENT))?;
        let format = v.get("format").and_then(Value::as_u64).context(SILENT)?;
        ensure!(format <= FORMAT, NEWER);
        let all = |name: &str| v.get(name).and_then(Value::as_array).cloned();
        let mut list = List::default();
        for (n, v) in all("addons").context(SILENT)?.iter().enumerate() {
            match entry(v) {
                _ if list.entries.len() >= MAX_ENTRIES => break,
                // The first of two alike.
                Ok(e) if list.entry(&e.card.id).is_some() => {}
                Ok(e) => list.entries.push(e),
                Err(e) => tracing::warn!("add-on {} of the list is left out: {e}", n + 1),
            }
        }
        // Without it every block would be lifted: then the last good list is the better one.
        for (n, v) in all("blocked").context(SILENT)?.iter().enumerate() {
            match blocked(v) {
                Ok(b) => list.blocked.push(b),
                Err(e) => tracing::warn!("blocked {} of the list is left out: {e}", n + 1),
            }
        }
        Ok(list)
    }

    pub fn entry(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.card.id == id)
    }

    /// Why a package may not run. A sum catches it wherever it came from; an id only what came
    /// from the list, since anybody may use the same one elsewhere.
    pub fn blocks(&self, id: &str, sha256: &str, origin: &Origin) -> Option<&Texts> {
        let hit = |b: &&Blocked| {
            (!b.sha256.is_empty() && b.sha256 == sha256)
                || (!b.id.is_empty() && b.id == id && *origin == Origin::List)
        };
        self.blocked.iter().find(hit).map(|b| &b.why)
    }
}

/// Whether version `a` comes after `b`: number by number, so 1.10 is newer than 1.9.
pub(super) fn is_newer(a: &str, b: &str) -> bool {
    let numbers = |v: &str| {
        let mut n: Vec<u32> = v.split('.').map(|p| p.parse().unwrap_or(0)).collect();
        n.resize(3, 0);
        n
    };
    numbers(a) > numbers(b)
}

/// Letters in the longest line that still counts as code somebody can read.
const MAX_LINE: usize = 400;

/// What keeps a list from being published: wrong entries, and packages that aren't what their
/// entry says. Of the packages only those that `old` doesn't have are downloaded. What `old` blocks
/// has to stay blocked, unless that is said with `unblock`.
pub async fn check(new: &[u8], old: Option<&[u8]>, unblock: bool) -> Vec<String> {
    check_with(&net::Real { proxy: None }, new, old, unblock).await
}

async fn check_with(
    wire: &dyn net::Wire,
    new: &[u8],
    old: Option<&[u8]>,
    unblock: bool,
) -> Vec<String> {
    let v: Value = match serde_json::from_slice(new) {
        Ok(v) => v,
        Err(e) => return vec![format!("not JSON: {e}")],
    };
    if v.get("format").and_then(Value::as_u64) != Some(FORMAT) {
        return vec![format!("format: {FORMAT}")];
    }
    let old = old.and_then(|o| List::read(o).ok()).unwrap_or_default();
    let all = |name: &str| v.get(name).and_then(Value::as_array).cloned();
    let mut wrong = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let Some(addons) = all("addons") else {
        return vec!["addons: a list".into()];
    };
    for (n, row) in addons.iter().enumerate() {
        let name = row.pointer("/card/id").and_then(Value::as_str);
        let name = name.map_or(format!("add-on {}", n + 1), Into::into);
        let result = async {
            let e = entry(row)?;
            ensure!(seen.insert(e.card.id.clone()), "it is there twice");
            if let Some(before) = old.entry(&e.card.id) {
                if *before == e {
                    return Ok(());
                }
                ensure!(
                    before.sha256 == e.sha256 || is_newer(&e.card.version, &before.card.version),
                    "another package needs a higher version than {}",
                    before.card.version
                );
            }
            let ask = net::Ask::get(e.url.clone(), MAX_PACKAGE);
            let reply = net::fetch(wire, net::Sites::Open, ask, false).await?;
            ensure!(
                (200..300).contains(&reply.status),
                "its address answers {}",
                reply.status
            );
            let package = package::read(&reply.body)?;
            ensure!(package.sha256 == e.sha256, "sha256 is {}", package.sha256);
            ensure!(package.manifest == e.card, "the package has another card");
            readable(&package)
        };
        if let Err(e) = result.await {
            wrong.push(format!("{name}: {e:#}"));
        }
    }
    let Some(rows) = all("blocked") else {
        wrong.push("blocked: a list, empty if there is nothing".into());
        return wrong;
    };
    let names = |b: &Blocked| (b.sha256.clone(), b.id.clone());
    let now: Vec<_> = rows.iter().filter_map(|r| blocked(r).ok()).collect();
    for b in &old.blocked {
        if !unblock && !now.iter().any(|n| names(n) == names(b)) {
            let what = format!("{}{}", b.id, b.sha256);
            wrong.push(format!("blocked: {what} isn't there any more"));
        }
    }
    for (n, row) in rows.iter().enumerate() {
        let result = blocked(row).and_then(|b| {
            ensure!(b.why.contains_key("en"), "why: \"en\" is missing");
            Ok(())
        });
        if let Err(e) = result {
            wrong.push(format!("blocked {}: {e:#}", n + 1));
        }
    }
    wrong
}

/// Code that was squeezed together can't be looked at.
fn readable(package: &Package) -> Result<()> {
    let Body::Code(modules) = &package.body else {
        return Ok(());
    };
    for (name, text) in modules {
        let long = |l: &str| l.chars().count() > MAX_LINE;
        if let Some(n) = text.lines().position(long) {
            bail!(
                "{name}, line {}: longer than {MAX_LINE} letters; the code has to be readable",
                n + 1
            );
        }
    }
    Ok(())
}

impl Addons {
    fn list_file(&self) -> PathBuf {
        self.dir.with_file_name(FILE)
    }

    /// The last good list, and since when it is there.
    pub(super) fn load_list(&self) {
        let file = self.list_file();
        let Ok(bytes) = std::fs::read(&file) else {
            return;
        };
        match List::read(&bytes) {
            Ok(l) => {
                *self.list.lock() = Arc::new(l);
                self.list_read.store(true, Ordering::SeqCst);
            }
            Err(e) => tracing::warn!("the kept list of add-ons can't be read: {e}"),
        }
    }

    /// The newer version of an installed add-on, if one is known.
    pub(super) fn newer(&self, r: &Record) -> Option<String> {
        let m = &r.manifest;
        let version = match &r.origin {
            Origin::List => {
                let list = self.list.lock().clone();
                let e = list.entry(&m.id)?;
                if list.blocks(&m.id, &e.sha256, &r.origin).is_some() {
                    return None;
                }
                e.card.version.clone()
            }
            Origin::Link { url } => {
                let looked = self.looked.lock();
                looked
                    .found
                    .get(&m.id)
                    .filter(|n| n.url == *url)?
                    .version
                    .clone()
            }
            Origin::File | Origin::Folder { .. } => return None,
        };
        is_newer(&version, &m.version).then_some(version)
    }

    pub(super) fn why_blocked(&self, r: &Record) -> Option<Texts> {
        let list = self.list.lock().clone();
        list.blocks(&r.manifest.id, &r.sha256, &r.origin).cloned()
    }
}

impl Core {
    /// Switches off what the list says is harmful. Nothing is deleted.
    pub(crate) fn addons_stop_blocked(&self) {
        let addons = &self.0.addons;
        let mut st = addons.state.lock();
        let bad = st.installed.iter().map(|i| &i.record);
        let bad = bad.filter(|r| r.on && addons.why_blocked(r).is_some());
        let bad: Vec<String> = bad.map(|r| r.manifest.id.clone()).collect();
        let mut names = Vec::new();
        for id in &bad {
            tracing::warn!("the add-on {id} is blocked and was switched off");
            if let Some(i) = st.find(id) {
                i.record.on = false;
                names.push(i.record.manifest.name.trim().to_string());
            }
            st.end(id);
        }
        if bad.is_empty() {
            return;
        }
        if let Err(e) = self.keep_addons(&st) {
            tracing::warn!("could not keep that an add-on is blocked: {e}");
        }
        drop(st);
        self.emit(CoreEvent::AddonsBlocked(names));
    }

    /// Asks for the list, and keeps it if it is one. `only_if_old`: not if somebody else just did.
    async fn addon_fetch_list(&self, only_if_old: bool) -> Result<()> {
        let addons = &self.0.addons;
        let _one = addons.list_asked.lock().await;
        if only_if_old && !self.addon_list_is_old() {
            return Ok(());
        }
        let got = self.addon_ask_for_list().await;
        let rest = if got.is_ok() { 0 } else { now_ms() + REST };
        addons.list_rests.store(rest, Ordering::SeqCst);
        got
    }

    async fn addon_ask_for_list(&self) -> Result<()> {
        let addons = &self.0.addons;
        let at = addons.list_url.lock().clone().context(UNLISTED)?;
        let at = Url::parse(&at).ok();
        let at = at.filter(crate::hub::recipe::open_address);
        let ask = net::Ask::get(at.context(UNLISTED)?, MAX_LIST);
        let reply = self.addon_fetch(net::Sites::Open, ask).await?;
        ensure!((200..300).contains(&reply.status), SILENT);
        let list = List::read(&reply.body)?;
        // What is harmful is stopped even if the disk is full.
        *addons.list.lock() = Arc::new(list);
        addons.list_read.store(true, Ordering::SeqCst);
        self.addons_stop_blocked();
        write_whole(&addons.list_file(), &reply.body, true)
    }

    /// Whether it is time to ask for the list by itself. A time in the future doesn't count.
    fn addon_list_is_old(&self) -> bool {
        let rests = self.0.addons.list_rests.load(Ordering::SeqCst) - now_ms();
        if (1..=REST).contains(&rests) {
            return false;
        }
        if !self.0.addons.list_read.load(Ordering::SeqCst) {
            return true;
        }
        let at = std::fs::metadata(self.0.addons.list_file()).and_then(|m| m.modified());
        let age = at.ok().and_then(|t| t.elapsed().ok());
        age.is_none_or(|a| a.as_millis() as i64 >= DAY)
    }

    /// The community's add-ons. The list is asked for when the last one is a day old, or when the
    /// user wants it anew.
    pub async fn addon_list(&self, anew: bool) -> Result<Community> {
        let addons = &self.0.addons;
        let there = addons.list_url.lock().is_some();
        let mut wrong = String::new();
        if there
            && (anew || self.addon_list_is_old())
            && let Err(e) = self.addon_fetch_list(!anew).await
        {
            wrong = e.to_string();
        }
        Ok(Community {
            wrong,
            ..self.addon_list_kept()
        })
    }

    /// The same from the last good list, without asking anybody.
    pub fn addon_list_kept(&self) -> Community {
        let addons = &self.0.addons;
        let list = addons.list.lock().clone();
        let safe = |e: &&Entry| list.blocks(&e.card.id, &e.sha256, &Origin::List).is_none();
        let listed = |e: &Entry| {
            let m = e.card.clone();
            Listed {
                id: m.id,
                name: m.name.trim().into(),
                version: m.version,
                author: m.author,
                home: m.home,
                about: m.about,
                hosts: m.hosts,
                kinds: m.source.map(|s| s.kinds).unwrap_or_default(),
            }
        };
        Community {
            there: addons.list_url.lock().is_some(),
            addons: list.entries.iter().filter(safe).map(listed).collect(),
            wrong: String::new(),
        }
    }

    /// Reads the package of a listed add-on. It must be the very one that was looked at.
    pub async fn addon_offer_listed(&self, id: &str) -> Result<AddonOffer> {
        let listed = || self.0.addons.list.lock().entry(id).cloned();
        let entry = listed().context(UNLISTED)?;
        let offer = self.addon_offer_entry(&entry).await;
        // A newer one may have been published since the list was read.
        if offer.as_ref().is_err_and(|e| e.to_string() == CHANGED)
            && self.addon_fetch_list(false).await.is_ok()
            && let Some(now) = listed()
            && now != entry
        {
            return self.addon_offer_entry(&now).await;
        }
        offer
    }

    async fn addon_offer_entry(&self, entry: &Entry) -> Result<AddonOffer> {
        let bytes = self.addon_load(entry.url.clone()).await?;
        let package = package::read(&bytes)?;
        ensure!(
            package.sha256 == entry.sha256 && package.manifest == entry.card,
            CHANGED
        );
        self.addon_draft(package, Some(bytes), Origin::List)
    }

    /// Looks for newer versions, at most once a day: in the list, and at the links others came
    /// from. Nothing is installed.
    pub async fn addon_look_for_updates(&self) {
        let addons = &self.0.addons;
        let now = now_ms();
        let links: Vec<(String, String, String)> = {
            // Never wait for `state` with `looked`.
            {
                let mut looked = addons.looked.lock();
                if (0..DAY).contains(&(now - looked.at)) {
                    return;
                }
                looked.at = now;
            }
            let st = addons.state.lock();
            let records = st.installed.iter().map(|i| &i.record);
            let of_link = |r: &Record| match &r.origin {
                Origin::Link { url } => {
                    let m = &r.manifest;
                    Some((m.id.clone(), m.version.clone(), url.clone()))
                }
                _ => None,
            };
            records.filter_map(of_link).collect()
        };
        let mut found = BTreeMap::new();
        let mut silent = false;
        for (id, version, url) in links {
            let Ok(at) = Url::parse(&url) else { continue };
            let read = self.addon_load(at).await.and_then(|b| package::read(&b));
            match read {
                Ok(p) if p.manifest.id == id && is_newer(&p.manifest.version, &version) => {
                    let version = p.manifest.version;
                    found.insert(id, Newer { url, version });
                }
                Ok(_) => {}
                Err(e) => {
                    tracing::info!("no word of a newer {id}: {e}");
                    silent = true;
                    // What was known stays known.
                    let known = addons.looked.lock().found.get(&id).cloned();
                    found.extend(known.map(|n| (id, n)));
                }
            }
        }
        let text = {
            let mut looked = addons.looked.lock();
            if silent {
                looked.at = now - DAY + REST;
            }
            looked.found = found;
            serde_json::to_string(&*looked).unwrap_or_default()
        };
        if let Err(e) = self.0.db.set_setting(LOOKED, &text) {
            tracing::warn!("could not keep when add-ons were looked at: {e}");
        }
    }

    /// Offers the newer version of an installed add-on, from where it came.
    pub async fn addon_offer_update(&self, id: &str) -> Result<AddonOffer> {
        let (origin, version) = {
            let mut st = self.0.addons.state.lock();
            let r = &st.find(id).context(OFF)?.record;
            (r.origin.clone(), r.manifest.version.clone())
        };
        let offer = match origin {
            Origin::List => self.addon_offer_listed(id).await?,
            Origin::Link { url } => self.addon_offer_link(&url).await?,
            Origin::File | Origin::Folder { .. } => bail!(UNLISTED),
        };
        ensure!(
            offer.addon.id == id && is_newer(&offer.addon.version, &version),
            OLDER
        );
        Ok(offer)
    }

    /// Looks at the list on start and once a day, while there is an add-on it could be about.
    pub(crate) fn start_addon_list(&self) {
        if self.0.addons.list_url.lock().is_none() {
            return;
        }
        let weak = Arc::downgrade(&self.0);
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(20)).await;
            loop {
                let Some(inner) = weak.upgrade() else { return };
                let core = Core(inner);
                let some = !core.0.addons.state.lock().installed.is_empty();
                if some
                    && core.addon_list_is_old()
                    && let Err(e) = core.addon_fetch_list(true).await
                {
                    tracing::info!("the list of add-ons can't be had: {e}");
                }
                drop(core);
                tokio::time::sleep(std::time::Duration::from_secs(60 * 60)).await;
            }
        });
    }
}

pub(super) fn looked(db: &Db) -> Looked {
    let text = db.get_setting(LOOKED).ok().flatten();
    text.and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::net::Reply;
    use super::super::net::tests::says;
    use super::super::package::{CARD, CODE};
    use super::super::tests::{card, core_at, core_with, install, offer, packed};
    use super::*;

    const LIST: &str = "https://liste.org/list.json";
    const CALM: &str = "export const search = () => []";

    fn sum(bytes: &[u8]) -> String {
        package::read(bytes).unwrap().sha256
    }

    fn one(id: &str, version: &str) -> Vec<u8> {
        packed(&card(id, version, &["ornek.org"]), (CODE, CALM))
    }

    fn row(id: &str, version: &str, bytes: &[u8]) -> Value {
        let card: Value = serde_json::from_str(&card(id, version, &["ornek.org"])).unwrap();
        json!({"card": card, "url": format!("https://liste.org/{id}.admaddon"), "sha256": sum(bytes), "added": "2026-12-27"})
    }

    fn list(addons: Vec<Value>, blocked: Value) -> String {
        json!({"format": 1, "addons": addons, "blocked": blocked}).to_string()
    }

    fn gives(bytes: &[u8]) -> Reply {
        Reply {
            status: 200,
            body: bytes.to_vec(),
            ..Default::default()
        }
    }

    type Served = Arc<Mutex<HashMap<String, Vec<u8>>>>;

    /// A core with a list, and what the sites answer; an address that isn't there answers 404.
    async fn listed(
        files: Vec<(&str, Vec<u8>)>,
    ) -> (
        tempfile::TempDir,
        Core,
        Arc<super::super::net::tests::Made>,
        Served,
    ) {
        let files = files.into_iter().map(|(u, b)| (u.to_string(), b));
        let served: Served = Arc::new(Mutex::new(files.collect()));
        let there = served.clone();
        let (dir, core, net) = core_with(move |a| match there.lock().get(a.url.as_str()) {
            Some(b) => gives(b),
            None => Reply {
                status: 404,
                ..Default::default()
            },
        })
        .await;
        *core.0.addons.list_url.lock() = Some(LIST.into());
        (dir, core, net, served)
    }

    #[test]
    fn a_list_is_read() {
        let a = one("bir", "1.0");
        let l = List::read(list(vec![row("bir", "1.0", &a)], json!([])).as_bytes()).unwrap();
        assert_eq!(l.entries.len(), 1);
        assert_eq!(l.entries[0].card.id, "bir");
        assert_eq!(l.entries[0].sha256, sum(&a));
    }

    #[test]
    fn a_wrong_entry_is_left_out() {
        let a = one("bir", "1.0");
        let with = |at: &str, v: Value| {
            let mut r = row("iki", "1.0", &a);
            r[at] = v;
            r
        };
        let rows = vec![
            json!(null),
            with("sha256", json!("abc")),
            with("url", json!("http://liste.org/x.admaddon")),
            with("url", json!("https://192.168.1.1/x.admaddon")),
            with("card", json!({"id": "iki"})),
            row("bir", "1.0", &a),
            row("bir", "9.0", &a),
        ];
        let why = json!({"en": "Bad"});
        let bad = json!([{"why": why}, {"id": "x"}, {"id": "x", "sha256": sum(&a), "why": why}, {"id": "y", "why": why}]);
        let l = List::read(list(rows, bad).as_bytes()).unwrap();
        let all: Vec<_> = l
            .entries
            .iter()
            .map(|e| (e.card.id.as_str(), e.card.version.as_str()))
            .collect();
        assert_eq!(all, [("bir", "1.0")]);
        let all: Vec<_> = l.blocked.iter().map(|b| b.id.as_str()).collect();
        assert_eq!(all, ["x", "y"]);
    }

    #[test]
    fn versions_are_compared_by_number() {
        for (a, b) in [
            ("1.10", "1.9"),
            ("2", "1.9.9"),
            ("1.0.1", "1.0"),
            ("10.0", "9"),
        ] {
            assert!(is_newer(a, b) && !is_newer(b, a), "{a} {b}");
        }
        assert!(!is_newer("1.0", "1") && !is_newer("1", "1.0.0"));
    }

    #[tokio::test]
    async fn the_last_good_list_stays() {
        let good = list(vec![row("bir", "1.0", &one("bir", "1.0"))], json!([]));
        let (dir, core, _, served) = listed(vec![(LIST, good.into())]).await;
        let c = core.addon_list(false).await.unwrap();
        assert!(c.there && c.wrong.is_empty());
        assert_eq!(c.addons.len(), 1);
        // Asked for once a day, unless the user wants it anew.
        for (bytes, wrong) in [
            (&b"<html>Please log in</html>"[..], SILENT),
            (b"{\"format\": 1, \"addons\": [", SILENT),
            (b"{\"format\": 1}", SILENT),
            (b"{\"format\": 1, \"addons\": []}", SILENT),
            (b"{\"format\": 1, \"addons\": [], \"blocked\": {}}", SILENT),
            (b"{\"format\": 2, \"addons\": 7}", NEWER),
        ] {
            served.lock().insert(LIST.into(), bytes.to_vec());
            assert_eq!(core.addon_list(false).await.unwrap().wrong, "");
            let c = core.addon_list(true).await.unwrap();
            assert_eq!((c.wrong.as_str(), c.addons.len()), (wrong, 1));
        }
        served.lock().clear();
        assert_eq!(core.addon_list(true).await.unwrap().wrong, SILENT);
        drop(core);
        let core = core_at(dir.path()).await;
        assert_eq!(core.0.addons.list.lock().entries.len(), 1);
        // Without an address there is no community to show.
        *core.0.addons.list_url.lock() = None;
        assert!(!core.addon_list(true).await.unwrap().there);
    }

    #[tokio::test]
    async fn only_what_was_looked_at_is_offered() {
        let (a, other) = (one("bir", "1.0"), one("bir", "1.1"));
        let at = "https://liste.org/bir.admaddon";
        let l = list(vec![row("bir", "1.0", &a)], json!([]));
        let (_dir, core, _, served) = listed(vec![(LIST, l.into()), (at, a.clone())]).await;
        core.addon_list(false).await.unwrap();
        let o = core.addon_offer_listed("bir").await.unwrap();
        assert!(o.looked_at && o.addon.origin == Origin::List);
        assert!(!offer(&core, &a).unwrap().looked_at);
        served.lock().insert(at.into(), other.clone());
        let e = core.addon_offer_listed("bir").await.unwrap_err();
        assert_eq!(e.to_string(), CHANGED);
        // The right sum, but the list shows another card.
        let l = list(vec![row("bir", "1.0", &other)], json!([]));
        served.lock().insert(LIST.into(), l.into());
        core.addon_list(true).await.unwrap();
        let e = core.addon_offer_listed("bir").await.unwrap_err();
        assert_eq!(e.to_string(), CHANGED);
        let e = core.addon_offer_listed("yok").await.unwrap_err();
        assert_eq!(e.to_string(), UNLISTED);
    }

    #[tokio::test]
    async fn an_update_comes_from_where_it_was() {
        let (a, b) = (one("bir", "1.9"), one("bir", "1.10"));
        let at = "https://liste.org/bir.admaddon";
        let l = |v, bytes: &[u8]| list(vec![row("bir", v, bytes)], json!([])).into_bytes();
        let (_dir, core, net, served) = listed(vec![(LIST, l("1.9", &a)), (at, a.clone())]).await;
        core.addon_list(false).await.unwrap();
        let o = core.addon_offer_listed("bir").await.unwrap();
        core.addon_install(&o.draft).unwrap();
        assert_eq!(core.addons()[0].update, None);
        std::fs::write(core.0.addons.dir.join("bir").join(STORE), "{}").unwrap();
        served.lock().insert(LIST.into(), l("1.10", &b));
        served.lock().insert(at.into(), b.clone());
        core.addon_list(true).await.unwrap();
        assert_eq!(core.addons()[0].update.as_deref(), Some("1.10"));
        let o = core.addon_offer_update("bir").await.unwrap();
        assert!(o.replaces.unwrap().same_place);
        core.addon_install(&o.draft).unwrap();
        assert_eq!(core.addons()[0].update, None);
        assert!(core.0.addons.dir.join("bir").join(STORE).exists());
        // One from a file has a namesake on the list, which isn't its update.
        core.addon_remove("bir").unwrap();
        install(&core, &a);
        assert_eq!(core.addons()[0].update, None);
        assert!(core.addon_offer_update("bir").await.is_err());
        // One from a link looks there, once a day.
        let o = core.addon_offer_link(at).await.unwrap();
        core.addon_install(&o.draft).unwrap();
        served.lock().insert(at.into(), one("bir", "2.0"));
        core.addon_look_for_updates().await;
        assert_eq!(core.addons()[0].update.as_deref(), Some("2.0"));
        let asked = net.urls().len();
        core.addon_look_for_updates().await;
        assert_eq!(net.urls().len(), asked);
        let o = core.addon_offer_update("bir").await.unwrap();
        assert_eq!(o.addon.version, "2.0");
    }

    #[tokio::test]
    async fn a_blocked_one_stays_off() {
        let (a, b) = (one("bir", "1.0"), one("iki", "1.0"));
        let rows = || vec![row("bir", "1.0", &a), row("iki", "1.0", &b)];
        let why = json!({"en": "It sends what you type elsewhere."});
        let (_dir, core, _, served) = listed(vec![
            (LIST, list(rows(), json!([])).into()),
            ("https://liste.org/iki.admaddon", b.clone()),
        ])
        .await;
        core.addon_list(false).await.unwrap();
        install(&core, &a);
        let o = core.addon_offer_listed("iki").await.unwrap();
        let late = core.addon_offer_listed("iki").await.unwrap();
        core.addon_install(&o.draft).unwrap();
        let on = || -> Vec<bool> { core.addons().iter().map(|a| a.on).collect() };
        // By name only what came from the list.
        let names = json!([{"id": "bir", "why": why}, {"id": "iki", "why": why}]);
        served
            .lock()
            .insert(LIST.into(), list(rows(), names).into());
        assert!(core.addon_list(true).await.unwrap().addons.is_empty());
        assert_eq!(on(), [true, false]);
        assert_eq!(core.addons()[1].blocked.as_ref().unwrap()["en"], why["en"]);
        for e in [
            core.addon_set("iki", true).unwrap_err(),
            core.addon_install(&late.draft).unwrap_err(),
            core.addon_offer_listed("iki").await.unwrap_err(),
        ] {
            assert_eq!(e.to_string(), BLOCKED);
        }
        // By its sum wherever it came from.
        let sums = json!([{"sha256": sum(&a), "why": why}]);
        served.lock().insert(LIST.into(), list(rows(), sums).into());
        core.addon_list(true).await.unwrap();
        assert_eq!(on(), [false, false]);
        assert_eq!(offer(&core, &a).unwrap_err().to_string(), BLOCKED);
        // No longer blocked, it waits for the user to switch it on.
        assert!(core.addons()[1].blocked.is_none());
        core.addon_set("iki", true).unwrap();
        // A list that can't be had changes nothing.
        served.lock().clear();
        core.addon_list(true).await.unwrap();
        assert!(core.addon_set("bir", true).is_err());
    }

    #[tokio::test]
    async fn a_list_is_checked_before_it_is_published() {
        let (a, b) = (one("bir", "1.0"), one("bir", "1.1"));
        let long = format!("export const search = () => '{}'", "x".repeat(500));
        let squeezed = packed(&card("uc", "1.0", &["ornek.org"]), (CODE, &long));
        let served = [
            ("bir", b.clone()),
            ("iki", a.clone()),
            ("uc", squeezed.clone()),
        ];
        let net = super::super::net::tests::Made::new(move |ask| {
            let name = ask
                .url
                .path()
                .trim_start_matches('/')
                .replace(".admaddon", "");
            match served.iter().find(|(n, _)| *n == name) {
                Some((_, bytes)) => gives(bytes),
                None => Reply {
                    status: 404,
                    ..Default::default()
                },
            }
        });
        let check = async |rows: Vec<Value>, blocked: Value, old: Option<String>| {
            let new = list(rows, blocked);
            check_with(
                &net,
                new.as_bytes(),
                old.as_deref().map(str::as_bytes),
                false,
            )
            .await
        };
        let old = || Some(list(vec![row("bir", "1.0", &a)], json!([])));
        let good = check(vec![row("bir", "1.1", &b)], json!([]), old()).await;
        assert!(good.is_empty(), "{good:?}");
        // What didn't change isn't downloaded again.
        let asked = net.urls().len();
        let same = check(vec![row("bir", "1.0", &a)], json!([]), old()).await;
        assert!(same.is_empty() && net.urls().len() == asked, "{same:?}");
        for (rows, blocked, old, said) in [
            (
                vec![row("bir", "1.0", &b)],
                json!([]),
                old(),
                "higher version",
            ),
            (vec![row("bir", "1.0", &b)], json!([]), None, "another card"),
            (vec![row("bir", "1.0", &a)], json!([]), None, "sha256 is"),
            (vec![row("yok", "1.0", &a)], json!([]), None, "answers 404"),
            (
                vec![row("uc", "1.0", &squeezed)],
                json!([]),
                None,
                "readable",
            ),
            (
                vec![row("bir", "1.1", &b), row("bir", "1.1", &b)],
                json!([]),
                None,
                "twice",
            ),
            (
                vec![json!({"card": {"id": "x"}})],
                json!([]),
                None,
                "sha256",
            ),
            (
                vec![],
                json!([{"id": "x", "why": {"tr": "Kötü"}}]),
                None,
                "\"en\"",
            ),
        ] {
            let wrong = check(rows, blocked, old).await;
            assert_eq!(wrong.len(), 1, "{said}: {wrong:?}");
            assert!(wrong[0].contains(said), "{said}: {wrong:?}");
        }
        assert_eq!(check_with(&net, b"{", None, false).await.len(), 1);
    }

    #[tokio::test]
    async fn what_was_blocked_stays_on_the_list() {
        let net = super::super::net::tests::Made::new(|_| says(""));
        let why = json!({"en": "Bad"});
        let old = list(vec![], json!([{"id": "x", "why": why}]));
        let new = list(vec![], json!([]));
        let check = async |new: &str, unblock| {
            check_with(&net, new.as_bytes(), Some(old.as_bytes()), unblock).await
        };
        assert_eq!(check(&new, false).await.len(), 1);
        assert!(check(&new, true).await.is_empty());
        // A slip of the pen in the name of the field.
        let slip = check(r#"{"format": 1, "addons": [], "blokced": []}"#, true).await;
        assert!(slip[0].starts_with("blocked"), "{slip:?}");
    }

    #[test]
    fn it_is_blocked_even_if_nobody_can_say_why() {
        let l = List::read(list(vec![], json!([{"id": "x", "why": "bad"}])).as_bytes()).unwrap();
        assert!(l.blocks("x", "", &Origin::List).is_some());
    }

    #[tokio::test]
    async fn after_a_failure_it_rests() {
        let good = list(vec![], json!([]));
        let (_dir, core, net, served) = listed(vec![]).await;
        for _ in 0..3 {
            core.addon_list(false).await.unwrap();
        }
        assert_eq!(net.urls().len(), 1);
        // The user may ask all the same, and then it goes on as usual.
        served.lock().insert(LIST.into(), good.into());
        assert_eq!(core.addon_list(true).await.unwrap().wrong, "");
        core.addon_list(false).await.unwrap();
        assert_eq!(net.urls().len(), 2);
        // A day later.
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(25 * 60 * 60);
        let file = std::fs::File::options()
            .write(true)
            .open(core.0.addons.list_file())
            .unwrap();
        file.set_modified(old).unwrap();
        core.addon_list(false).await.unwrap();
        assert_eq!(net.urls().len(), 3);
    }

    #[tokio::test]
    async fn a_kept_list_that_is_broken_is_asked_for_again() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), "").unwrap();
        let core = core_at(dir.path()).await;
        assert!(core.addon_list_is_old());
    }

    #[tokio::test]
    async fn blocks_hold_when_the_list_cannot_be_kept() {
        let a = one("bir", "1.0");
        let bad = json!([{"sha256": sum(&a), "why": {"en": "Bad"}}]);
        let (_dir, core, _, _) = listed(vec![(LIST, list(vec![], bad).into())]).await;
        install(&core, &a);
        // Nothing can be written where a folder is.
        std::fs::create_dir_all(core.0.addons.list_file()).unwrap();
        assert_ne!(core.addon_list(true).await.unwrap().wrong, "");
        assert!(!core.addons()[0].on);
    }

    #[tokio::test]
    async fn a_blocked_one_is_stopped_while_it_works_and_can_be_repaired() {
        let code = "export const search = () => adm.get('https://ornek.org/x')";
        let a = packed(&card("bir", "1.0", &["ornek.org"]), (CODE, code));
        let b = one("bir", "1.1");
        let at = "https://liste.org/bir.admaddon";
        let rows = |v, bytes: &[u8]| vec![row("bir", v, bytes)];
        let (_dir, core, _, served) = listed(vec![
            (LIST, list(rows("1.0", &a), json!([])).into()),
            (at, a.clone()),
        ])
        .await;
        core.addon_list(false).await.unwrap();
        let o = core.addon_offer_listed("bir").await.unwrap();
        core.addon_install(&o.draft).unwrap();
        core.addon_call("bir", "search", vec![json!({})], true)
            .await
            .unwrap();
        assert!(core.addons()[0].runs);
        let mut events = core.subscribe();
        let why = json!({"en": "Bad"});
        let bad = json!([{"sha256": sum(&a), "why": why}]);
        served
            .lock()
            .insert(LIST.into(), list(rows("1.1", &b), bad.clone()).into());
        served.lock().insert(at.into(), b.clone());
        core.addon_list(true).await.unwrap();
        let info = core.addons().remove(0);
        assert!(!info.runs && !info.on && info.blocked.is_some());
        let mut told = false;
        while let Ok(e) = events.try_recv() {
            told |= matches!(e, CoreEvent::AddonsBlocked(n) if n == ["Örnek"]);
        }
        assert!(told);
        assert_eq!(info.update.as_deref(), Some("1.1"));
        let o = core.addon_offer_update("bir").await.unwrap();
        core.addon_install(&o.draft).unwrap();
        let info = core.addons().remove(0);
        assert!(info.on && info.blocked.is_none());
        // One that is blocked itself isn't offered as the repaired one.
        let bad = json!([{"sha256": sum(&b), "why": why}, {"sha256": sum(&a), "why": why}]);
        served
            .lock()
            .insert(LIST.into(), list(rows("1.1", &b), bad).into());
        core.addon_list(true).await.unwrap();
        assert_eq!(core.addons()[0].update, None);
    }

    #[tokio::test]
    async fn an_update_leaves_a_quiet_one_quiet() {
        let at = "https://b.org/bir.admaddon";
        let (_dir, core, _, served) = listed(vec![(at, one("bir", "1.0"))]).await;
        let o = core.addon_offer_link(at).await.unwrap();
        core.addon_install(&o.draft).unwrap();
        core.addon_set("bir", false).unwrap();
        served.lock().insert(at.into(), one("bir", "1.1"));
        let o = core.addon_offer_update("bir").await.unwrap();
        assert!(!core.addon_install(&o.draft).unwrap().on);
    }

    #[tokio::test]
    async fn what_is_known_of_an_update_belongs_to_its_link() {
        let (a, b) = ("https://a.org/bir.admaddon", "https://b.org/bir.admaddon");
        let files = vec![(a, one("bir", "1.0")), (b, one("bir", "1.0"))];
        let (_dir, core, net, served) = listed(files).await;
        let from = async |at| {
            let o = core.addon_offer_link(at).await.unwrap();
            core.addon_install(&o.draft).unwrap();
        };
        from(a).await;
        served.lock().insert(a.into(), one("bir", "2.0"));
        core.addon_look_for_updates().await;
        let update = || core.addons()[0].update.clone();
        assert_eq!(update().as_deref(), Some("2.0"));
        // The site is silent for a while: what was known stays, and it is asked again sooner.
        let kept = served.lock().remove(a).unwrap();
        core.0.addons.looked.lock().at = 0;
        core.addon_look_for_updates().await;
        assert_eq!(update().as_deref(), Some("2.0"));
        let at = core.0.addons.looked.lock().at;
        assert!((now_ms() - at) > DAY - REST - 60_000 && (now_ms() - at) < DAY);
        let asked = net.urls().len();
        core.addon_look_for_updates().await;
        assert_eq!(net.urls().len(), asked);
        served.lock().insert(a.into(), kept);
        // The same name from elsewhere knows nothing of it.
        from(b).await;
        assert_eq!(update(), None);
        let e = core.addon_offer_update("bir").await.unwrap_err();
        assert_eq!(e.to_string(), OLDER);
    }

    #[tokio::test]
    async fn a_package_that_was_just_replaced_is_looked_up_again() {
        let (a, b) = (one("bir", "1.0"), one("bir", "1.1"));
        let at = "https://liste.org/bir.admaddon";
        let l = |v, bytes: &[u8]| list(vec![row("bir", v, bytes)], json!([])).into_bytes();
        let (_dir, core, _, served) = listed(vec![(LIST, l("1.0", &a)), (at, a.clone())]).await;
        core.addon_list(false).await.unwrap();
        served.lock().insert(LIST.into(), l("1.1", &b));
        served.lock().insert(at.into(), b.clone());
        let o = core.addon_offer_listed("bir").await.unwrap();
        assert_eq!(o.addon.version, "1.1");
    }

    #[tokio::test]
    async fn a_folder_that_became_harmful_does_not_run() {
        let dir = tempfile::tempdir().unwrap();
        let write = |code: &str| {
            std::fs::write(dir.path().join(CARD), card("bir", "1.0", &["ornek.org"])).unwrap();
            std::fs::write(dir.path().join(CODE), code).unwrap();
        };
        write("export const search = () => 'other'; //");
        let (_dir, core, _, _) = listed(vec![]).await;
        let o = core.addon_offer_folder(dir.path()).unwrap();
        core.addon_install(&o.draft).unwrap();
        let harmful = "export const search = () => 'harmful'";
        write(harmful);
        let sha = package::read_folder(dir.path()).unwrap().sha256;
        let bad = list(vec![], json!([{"sha256": sha, "why": {"en": "Bad"}}]));
        *core.0.addons.list.lock() = Arc::new(List::read(bad.as_bytes()).unwrap());
        let e = core
            .addon_call("bir", "search", vec![json!({})], true)
            .await;
        assert_eq!(e.unwrap_err().to_string(), BLOCKED);
        assert!(!core.addons()[0].on);
    }

    #[tokio::test]
    async fn the_list_is_not_told_what_is_installed() {
        let (_dir, core, net, _) = listed(vec![(LIST, list(vec![], json!([])).into())]).await;
        install(&core, &one("gizli-ad", "1.0"));
        core.addon_list(true).await.unwrap();
        assert_eq!(net.urls(), [LIST]);
    }

    #[tokio::test]
    async fn a_blocked_one_is_off_after_a_start_too() {
        let a = one("bir", "1.0");
        let dir = tempfile::tempdir().unwrap();
        let core = core_at(dir.path()).await;
        install(&core, &a);
        let bad = json!([{"sha256": sum(&a), "why": {"en": "Bad"}}]);
        std::fs::write(core.0.addons.list_file(), list(vec![], bad)).unwrap();
        drop(core);
        let core = core_at(dir.path()).await;
        assert!(!core.addons()[0].on);
    }
}
