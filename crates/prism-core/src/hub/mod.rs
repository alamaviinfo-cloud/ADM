//! The hub: free films, pictures, sounds, books and programs found by words instead of an
//! address. A source is a [`recipe::Recipe`]; some come with the app (`sources.json`), others
//! can be added as text. The catalogs of programs are read by [`apps`]. Files are downloaded like
//! any other link.

mod apps;
mod feed;
mod find;
mod learn;
mod license;
mod page;
pub(crate) mod pick;
pub mod recipe;
pub mod topics;

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use apps::{Shop, shop, system};
pub use learn::Hint;
use learn::{Learned, Lesson};
pub use license::License;
use recipe::{Recipe, at, fill, open_address, plain_words, search_url, text};

use crate::addons::package::Body;
use crate::addons::works::{self, PREFIX};
use crate::addons::{AddonInfo, net, refusal};
use crate::manager::{Core, NewItem, StartMode, sanitize_name};
use crate::model::DownloadItem;

/// The errors of a source, for the window's own words.
pub const BUSY: &str = "source-busy";
pub const SILENT: &str = "source-silent";
pub const NOT_A_SOURCE: &str = "not-a-source";
pub const TAKEN: &str = "source-taken";
/// The site lets no program in, or wants a login. That is its answer; nothing goes around it.
pub const CLOSED: &str = "source-closed";
pub const MISSING: &str = "source-missing";
/// An address of this computer or the home network.
pub const HOME: &str = "source-home";
/// What was learned has been forgotten since: ADM was started again, or much was learned after it.
pub const NO_DRAFT: &str = "source-draft";
/// A feed whose entries have nothing to download, such as news.
pub const NO_FILES: &str = "source-nofiles";
/// A web page with nothing on it that a program can read.
pub const PAGE_ONLY: &str = "source-page";
/// A search address in which the word looked for can't be told.
pub const NO_WORD: &str = "source-word";

const ADDED: &str = "hub_sources";
/// How ADM introduces itself to sources, and to the makers of programs.
pub(crate) const OWN_NAME: &str = concat!("ADM/", env!("CARGO_PKG_VERSION"));
const MAX_ANSWER: usize = 16 * 1024 * 1024;
const MAX_RECIPE: usize = 256 * 1024;
const MAX_ADDED: usize = 100;
/// More files than this in one work aren't listed.
pub(crate) const MAX_FILES: usize = 500;
/// Most results taken of a page whose size the site decides.
pub(crate) const MAX_PAGE: usize = 200;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceInfo {
    pub id: String,
    pub name: String,
    pub home: String,
    pub hosts: Vec<String>,
    pub kinds: Vec<&'static str>,
    /// The computers it has programs for.
    pub systems: Vec<&'static str>,
    pub on: bool,
    /// Added by the user, and removable.
    pub added: bool,
    /// The search to open in the browser, of a site that lets no program in.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub browser: String,
    /// Its results are read from web pages, whose size the site decides.
    pub page: bool,
    /// Its results aren't where they were any more.
    pub changed: bool,
    /// The add-on it is, by its id.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub addon: String,
}

/// What is remembered while the app runs: sources learned but not added yet, and searches that
/// found nothing on a page source.
#[derive(Default)]
pub(crate) struct Memory {
    drafts: Vec<(String, Recipe)>,
    misses: HashMap<String, HashSet<String>>,
    changed: HashSet<String>,
    /// Pages read a moment ago, so that a click on one or a second look asks the site for nothing
    /// it has just given.
    pages: Vec<(Instant, Url, Page)>,
}
/// Where an answer came from in the end, and its body.
type Page = (Url, Vec<u8>);
const PAGES: usize = 16;
const PAGE_FOR: Duration = Duration::from_secs(120);
/// How long a page may take to be read.
const READ: Duration = Duration::from_secs(30);

impl Memory {
    fn page(&mut self, url: &Url) -> Option<Page> {
        self.pages.retain(|(at, ..)| at.elapsed() < PAGE_FOR);
        let known = self.pages.iter().find(|(_, u, _)| u == url);
        known.map(|(.., p)| p.clone())
    }

    fn keep_page(&mut self, url: &Url, page: &Page) {
        if page.1.len() > MAX_RECIPE * 4 {
            return;
        }
        if self.pages.len() >= PAGES {
            self.pages.remove(0);
        }
        self.pages.push((Instant::now(), url.clone(), page.clone()));
    }
}
/// Drafts that are kept; the older ones are forgotten.
pub(crate) const DRAFTS: usize = 12;
/// How long a site may take to be learned.
const LOOK: Duration = Duration::from_secs(80);
/// Different searches without a result before a page source is looked at.
const MISSES: usize = 3;

/// A source learned from a site, before it is added.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearnedSource {
    pub draft: String,
    pub source: SourceInfo,
    pub recipe: String,
    pub examples: Vec<String>,
    /// The page they are on, to show the right list by clicking there.
    pub at: String,
    /// Whether the works that were looked at have files.
    pub files: bool,
    /// Only the list on one page: the words stay here.
    pub local: bool,
    /// One of the user's own sources is changed by it.
    pub again: bool,
}

/// What came of looking at a site.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "step", rename_all = "camelCase")]
pub enum Looked {
    Found {
        offers: Vec<LearnedSource>,
    },
    NoSearch,
    /// `at`: a search to click a result on.
    NoList {
        at: String,
    },
    Closed {
        offers: Vec<LearnedSource>,
    },
    Drawn {
        offers: Vec<LearnedSource>,
    },
}

/// One work a source found.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Found {
    pub source: String,
    /// What an add-on calls it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
    pub kind: String,
    pub title: String,
    pub by: String,
    pub year: String,
    pub license: Option<License>,
    pub thumb: String,
    pub page: String,
    /// The file, or where its files are listed.
    pub file: String,
    pub files: String,
    pub file_name: String,
    pub size: Option<u64>,
    pub seconds: Option<u64>,
    pub width: Option<u64>,
    pub height: Option<u64>,
    /// What it is, in a sentence.
    pub note: String,
    /// Of a program: its version, and the system it is looked for on.
    pub version: String,
    pub system: String,
    /// The files that came with the result.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub own: Vec<FoundFile>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct FoundFile {
    pub name: String,
    pub url: String,
    pub size: Option<u64>,
    pub seconds: Option<u64>,
    pub height: Option<u64>,
    pub original: bool,
    /// What most people want of this work; ticked from the start.
    pub best: bool,
    /// The sum the source gives for it ("sha256:…"); the download is checked against it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub checksum: String,
    /// Of a program: the system ("mac") and the processor ("arm64") it is for, if known.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub system: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub arch: String,
    /// Of a program: its server only gives it to browsers.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub browser: bool,
}

/// A work opened: its files, and what the source only says now.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Opened {
    pub files: Vec<FoundFile>,
    pub license: Option<License>,
    pub by: String,
    pub note: String,
    pub page: String,
}

/// How a site is asked.
struct Ask {
    max: usize,
    within: Duration,
    /// The answer may come compressed.
    packed: bool,
    /// Sent as JSON.
    body: Option<Value>,
}

impl Default for Ask {
    fn default() -> Ask {
        Ask {
            max: MAX_ANSWER,
            within: Duration::from_secs(30),
            packed: false,
            body: None,
        }
    }
}

/// A recipe read but not added yet: what it is and which sites it would ask.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Offered {
    pub source: SourceInfo,
    pub recipe: String,
}

/// What a pasted text or address turned out to be.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "step", rename_all = "camelCase")]
pub enum Checked {
    Ready(Offered),
    /// One of the user's own sources asks this address already; `recipe` is theirs.
    Known(Offered),
    /// Several feeds; one of their addresses is to be checked next.
    Choose {
        choices: Vec<find::Choice>,
    },
    /// JSON nobody described yet: the window asks what is what.
    Map(Sample),
    /// Lists found on web pages, the likeliest first.
    Lists {
        offers: Vec<LearnedSource>,
    },
}

/// An answer of a search, to show where its title and file are.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sample {
    pub id: String,
    pub name: String,
    pub home: String,
    pub host: String,
    /// The search's address with its gaps.
    pub url: String,
    pub lists: Vec<find::Listed>,
}

/// What a recipe finds before it is added.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tried {
    pub found: Vec<Found>,
    /// How many results the site gave, readable or not.
    pub seen: usize,
    /// How many files the first work that has any has.
    pub files: usize,
    /// What a JSON answer looks like, to choose again what is what.
    pub lists: Vec<find::Listed>,
}

/// Reads an answer away from the threads that everything else runs on: it may be large.
async fn read_apart(body: Vec<u8>, url: Url) -> Result<Value> {
    tokio::task::spawn_blocking(move || read_answer(&body, &url))
        .await
        .map_err(|_| anyhow!(SILENT))?
}

/// The same for a web page.
async fn apart<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    tokio::time::timeout(READ, tokio::task::spawn_blocking(work))
        .await
        .map_err(|_| anyhow!(SILENT))?
        .map_err(|_| anyhow!(SILENT))
}

/// Undoes gzip, but never into more than `max`.
fn unpack(packed: &[u8], max: usize) -> Result<Vec<u8>> {
    use std::io::Read;
    let mut out = Vec::new();
    flate2::read::MultiGzDecoder::new(packed)
        .take(max as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|_| anyhow!(SILENT))?;
    if out.len() > max {
        bail!(SILENT);
    }
    Ok(out)
}

/// Whether what was learned is a source of the user's that they taught before.
fn takes_the_place(new: &Recipe, old: &Recipe) -> bool {
    let [s] = &old.search[..] else { return false };
    let url = &new.search[0].url;
    s.url == *url || ((s.html.is_some() || s.browser) && find::same_search(&s.url, url))
}

/// The recipe under an id nobody has.
fn renamed(mut r: Recipe, taken: &[String]) -> Recipe {
    if taken.contains(&r.id) {
        r.id = find::free_id(&r.id, taken);
    }
    r
}

/// The address to search with, out of one that gave JSON: its word becomes a gap. One without any
/// question is a whole list, such as an archive somebody keeps in one file.
fn search_address(own: &str) -> Option<String> {
    find::template(own).or_else(|| {
        let whole = Url::parse(own).ok()?;
        whole.query().is_none().then(|| own.to_string())
    })
}

/// What is looked for where the user gave no word.
const TRIAL: &str = "moon";

/// A search address with its gaps filled for a first look.
fn trial(url: &str) -> Result<Url> {
    let filled = url
        .replace("{query}", TRIAL)
        .replace("{count}", &recipe::PAGE.to_string())
        .replace("{page}", "1")
        .replace("{start}", "1")
        .replace("{offset}", "0");
    Url::parse(&filled).map_err(|_| anyhow!(NOT_A_SOURCE))
}

fn built_in() -> &'static [Recipe] {
    static ALL: std::sync::LazyLock<Vec<Recipe>> = std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!("sources.json")).expect("the app's own sources")
    });
    &ALL
}

/// The ids of the sources that come with the app.
fn own_ids() -> Vec<String> {
    let recipes = built_in().iter().map(|r| r.id.clone());
    recipes
        .chain(apps::SHOPS.iter().map(|s| s.id.to_string()))
        .collect()
}

/// Letters that are written as their numbers: "&#8217;" and "&#x2019;".
fn numbered(s: &str) -> String {
    let mut parts = s.split("&#");
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let letter = part.split_once(';').and_then(|(n, rest)| {
            let code = match n.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16),
                None => n.parse(),
            };
            Some((char::from_u32(code.ok()?)?, rest))
        });
        match letter {
            Some((c, rest)) => {
                out.push(if c.is_control() { ' ' } else { c });
                out.push_str(rest);
            }
            None => {
                out.push_str("&#");
                out.push_str(part);
            }
        }
    }
    out
}

/// Text without markup, on one line, cut where it is too long for a title or a note.
pub(crate) fn tidy(s: &str) -> String {
    unmarked(s).chars().take(300).collect()
}

/// Text without markup, on one line.
pub(crate) fn unmarked(s: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => {
                tag = false;
                out.push(' ');
            }
            _ if tag => {}
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    // A lone "<" isn't markup.
    let out = numbered(if tag { s } else { &out });
    let out = [
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&nbsp;", " "),
        ("&amp;", "&"),
    ]
    .iter()
    .fold(out, |s, (a, b)| s.replace(a, b));
    let words: Vec<&str> = out.split_whitespace().collect();
    words.join(" ")
}

/// The first year in a date or a sentence.
pub(crate) fn year(s: &str) -> String {
    let digits: Vec<char> = s.chars().collect();
    digits
        .windows(4)
        .enumerate()
        .find(|(i, w)| {
            w.iter().all(char::is_ascii_digit)
                && matches!(w[0], '1' | '2')
                && !digits.get(i + 4).is_some_and(char::is_ascii_digit)
                && !(*i > 0 && digits[i - 1].is_ascii_digit())
        })
        .map(|(_, w)| w.iter().collect())
        .unwrap_or_default()
}

/// An https address as the site gave it, or nothing.
pub(crate) fn address(s: &str) -> String {
    let s = s.trim();
    let s = match s.strip_prefix("http://") {
        Some(rest) => format!("https://{rest}"),
        None if s.starts_with("//") => format!("https:{s}"),
        None => s.to_string(),
    };
    Url::parse(&s)
        .ok()
        .filter(open_address)
        .map(String::from)
        .unwrap_or_default()
}

/// The same, for a site that leaves its own name out ("/files/a.pdf").
fn address_at(home: Option<&Url>, s: &str) -> String {
    match home {
        Some(home) if s.starts_with('/') && !s.starts_with("//") => home
            .join(s)
            .map(|u| address(u.as_str()))
            .unwrap_or_default(),
        _ => address(s),
    }
}

/// "61", "61.4", "1:01" or "1:02:03" as seconds; a zero says nothing.
pub(crate) fn seconds(s: &str) -> Option<u64> {
    let n = s.split(':').try_fold(0.0, |sum, p| {
        p.trim().parse::<f64>().ok().map(|n| sum * 60.0 + n)
    })?;
    (n.is_finite() && n >= 1.0).then_some(n.round() as u64)
}

pub(crate) fn number(s: &str) -> Option<u64> {
    s.trim()
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && *n >= 1.0)
        .map(|n| n as u64)
}

/// What a site answered, as JSON; `url` is where it came from.
fn read_answer(body: &[u8], url: &Url) -> Result<Value> {
    if feed::is_markup(body) {
        return feed::read(body, url).ok_or_else(|| anyhow!(SILENT));
    }
    serde_json::from_slice(body).map_err(|_| anyhow!(SILENT))
}

/// Letters as people type them in a hurry: small, and without the marks of Turkish ones.
fn plain(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| *c != '\u{307}')
        .map(|c| match c {
            'ı' => 'i',
            'ş' => 's',
            'ğ' => 'g',
            'ç' => 'c',
            'ö' => 'o',
            'ü' => 'u',
            c => c,
        })
        .collect()
}

/// One page of the works that have all the words, for a source that can't be searched. Its own
/// name counts too: the chapters of a book don't repeat the book's title.
fn matching(r: &Recipe, found: Vec<Found>, words: &str, page: usize) -> Vec<Found> {
    let words = plain(words);
    found
        .into_iter()
        .filter(|f| {
            let text = plain(&format!("{} {} {}", f.title, f.by, r.name));
            words.split_whitespace().all(|w| text.contains(w))
        })
        .skip(page.saturating_sub(1) * recipe::PAGE)
        .take(recipe::PAGE)
        .collect()
}

/// A sum as a site writes it ("sha256:…"), or nothing.
pub(crate) fn checksum(s: &str) -> String {
    let s = s.trim().to_ascii_lowercase();
    match s.split_once(':') {
        Some(("sha256" | "sha1" | "md5", hex))
            if hex.len() >= 32 && hex.bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            s
        }
        _ => String::new(),
    }
}

/// The works in a source's answer.
fn read_results(r: &Recipe, s: &recipe::Search, kind: &str, answer: &Value) -> Result<Vec<Found>> {
    // Some sites leave the list out when there is nothing.
    let Some(list) = at(answer, &s.list).and_then(Value::as_array) else {
        if answer.get("error").is_some() {
            bail!(BUSY);
        }
        return Ok(Vec::new());
    };
    let mut list: Vec<&Value> = list.iter().collect();
    if let Some(place) = &s.sort {
        list.sort_by_key(|v| at(v, place).and_then(Value::as_i64).unwrap_or(i64::MAX));
    }
    let t = &s.item;
    // Of a source that can't be searched everything is read; `matching` takes a page of it. A site
    // that isn't told how many to give has its own pages, and what is cut off one never comes back.
    let counted = ["{count}", "{offset}", "{start}"]
        .iter()
        .any(|g| s.url.contains(g));
    let most = match (s.local, counted) {
        (true, _) => usize::MAX,
        (_, true) => recipe::PAGE,
        _ => MAX_PAGE,
    };
    // The site can't be asked for one kind alone, so what is clearly another kind is left out.
    let mixed = s.kinds.len() > 1 && !s.url.contains("{kind}");
    let home = Url::parse(&r.home).ok();
    let found = list.into_iter().take(most).filter_map(|v| {
        let get = |p: &str| at(v, p).and_then(text);
        let field = |name: &str, template: &str| {
            let s_ = tidy(&fill(template, &get, false));
            match s.cut.get(name).and_then(|c| s_.strip_prefix(c.as_str())) {
                Some(rest) => rest.trim().to_string(),
                None => s_,
            }
        };
        let link = |template: &str| address_at(home.as_ref(), &fill(template, &get, true));
        let raw = |template: &str| fill(template, &get, false);
        let title = field("title", &t.title);
        let mut own = Some(t.inside.as_str())
            .filter(|i| !i.is_empty())
            .and_then(|i| at(v, i))
            .map(|l| files_in(r, kind, l, v))
            .unwrap_or_default();
        // Of files whose names say nothing the first one is the work.
        if let Some(first) = own.first_mut().filter(|f| !f.best) {
            first.best = true;
        }
        let file = match own.first() {
            Some(f) => f.url.clone(),
            None => link(&t.file),
        };
        // Only a list this source may ask for.
        let files = Some(link(&t.files))
            .filter(|f| own.is_empty() && Url::parse(f).is_ok_and(|u| r.may_ask(&u)))
            .filter(|f| !s.skip.iter().any(|x| f.contains(x.as_str())))
            .unwrap_or_default();
        if title.is_empty() || (file.is_empty() && files.is_empty()) {
            return None;
        }
        if mixed {
            let names = own
                .iter()
                .map(|f| f.name.clone())
                .chain(pick::last_part(&file));
            let kinds: Vec<_> = names.filter_map(|n| pick::kind_of(&n)).collect();
            if !kinds.is_empty() && !kinds.contains(&kind) {
                return None;
            }
        }
        let mut name = field("fileName", &t.file_name);
        if name.is_empty() {
            name = pick::name_for(&title, &file, &raw(&t.ending));
        }
        let license = License::read(&raw(&t.license), &raw(&t.license_name)).or_else(|| {
            let own = r.license.as_deref()?;
            let mut l = License::read(own, own)?;
            if let Some(p) = &r.license_page {
                l.url = address(p);
            }
            Some(l)
        });
        Some(Found {
            source: r.id.clone(),
            kind: kind.into(),
            by: field("by", &t.by),
            year: year(&raw(&t.year)),
            license,
            thumb: link(&t.thumb),
            page: link(&t.page),
            file_name: if name.is_empty() {
                name
            } else {
                sanitize_name(&name)
            },
            size: number(&raw(&t.size)),
            seconds: seconds(&raw(&t.seconds))
                .or_else(|| number(&raw(&t.millis)).map(|n| n.div_ceil(1000))),
            width: number(&raw(&t.width)),
            height: number(&raw(&t.height)),
            title: pick::without_ending(&title).to_string(),
            note: field("note", &t.note),
            file,
            files,
            own,
            ..Default::default()
        })
    });
    Ok(found.collect())
}

/// The files in a work's own list.
fn read_files(r: &Recipe, kind: &str, answer: &Value) -> Vec<FoundFile> {
    match r.files.as_ref().and_then(|f| at(answer, &f.list)) {
        Some(list) => files_in(r, kind, list, answer),
        None => Vec::new(),
    }
}

/// The files of `list`, a part of `answer`.
fn files_in(r: &Recipe, kind: &str, list: &Value, answer: &Value) -> Vec<FoundFile> {
    let (Some(f), Some(list)) = (&r.files, list.as_array()) else {
        return Vec::new();
    };
    let home = Url::parse(&r.home).ok();
    let mut files: Vec<FoundFile> = list
        .iter()
        .filter_map(|v| {
            // `{/a.b}` is read from the whole answer, the rest from this file.
            let get = |p: &str| match p.strip_prefix('/') {
                Some(p) => at(answer, p).and_then(text),
                None => at(v, p).and_then(text),
            };
            let raw = |template: &str| fill(template, &get, false);
            let url = address_at(home.as_ref(), &fill(&f.item.url, &get, true));
            if url.is_empty() {
                return None;
            }
            let name = Some(raw(&f.item.name))
                .filter(|n| !n.is_empty())
                .or_else(|| pick::last_part(&url))?;
            if f.skip.iter().any(|s| name.contains(s.as_str())) {
                return None;
            }
            let original = raw(&f.item.original);
            Some(FoundFile {
                name,
                url,
                size: number(&raw(&f.item.size)),
                seconds: seconds(&raw(&f.item.seconds)),
                height: number(&raw(&f.item.height)),
                original: !original.is_empty() && f.original.as_deref() == Some(original.as_str()),
                checksum: checksum(&raw(&f.item.sum)),
                ..Default::default()
            })
        })
        .take(MAX_FILES)
        .collect();
    // Which program fits depends on the computer; `apps::system` ticks it.
    if kind != apps::KIND {
        pick::mark_best(kind, &mut files);
    }
    // The ones to take first, the rest as the site has them.
    files.sort_by_key(|f| !f.best);
    files
}

/// "Title — by whom, licence · page": the credit most licences ask for, kept with the file.
fn credit(f: &Found) -> String {
    let mut s = f.title.clone();
    if !f.version.is_empty() {
        s.push_str(&format!(" {}", f.version));
    }
    if !f.by.is_empty() {
        s.push_str(&format!(" — {}", f.by));
    }
    if let Some(l) = &f.license {
        s.push_str(&format!(", {}", l.name));
    }
    if !f.page.is_empty() {
        s.push_str(&format!(" · {}", f.page));
    }
    s
}

impl Core {
    fn added_sources(&self) -> Vec<Recipe> {
        let mut taken = own_ids();
        self.0
            .db
            .get_setting(ADDED)
            .ok()
            .flatten()
            .and_then(|t| serde_json::from_str::<Vec<Recipe>>(&t).ok())
            .unwrap_or_default()
            .into_iter()
            // Written by an older version, or by hand.
            .filter(|r| r.check().is_ok())
            .map(|r| {
                // The app may have got a source of its own with this id since.
                let r = renamed(r, &taken);
                taken.push(r.id.clone());
                r
            })
            .collect()
    }

    /// The ids no new source can have.
    fn taken_ids(&self) -> Vec<String> {
        let added = self.added_sources();
        let added = added.into_iter().map(|r| r.id);
        own_ids().into_iter().chain(added).collect()
    }

    fn keep_sources(&self, all: &[Recipe]) -> Result<()> {
        Ok(self.0.db.set_setting(ADDED, &serde_json::to_string(all)?)?)
    }

    fn source(&self, id: &str) -> Result<Recipe> {
        if let Some(addon) = id.strip_prefix(PREFIX) {
            return match &self.addon_package(addon)?.body {
                Body::Recipe(r) => Ok(Recipe {
                    id: id.into(),
                    ..(**r).clone()
                }),
                Body::Code(_) => bail!(NOT_A_SOURCE),
            };
        }
        built_in()
            .iter()
            .find(|r| r.id == id)
            .cloned()
            .or_else(|| self.added_sources().into_iter().find(|r| r.id == id))
            .ok_or_else(|| anyhow!(NOT_A_SOURCE))
    }

    fn source_info(&self, r: &Recipe, added: bool) -> SourceInfo {
        SourceInfo {
            id: r.id.clone(),
            name: r.name.trim().into(),
            home: r.home.clone(),
            hosts: r.hosts.clone(),
            kinds: r.kinds(),
            systems: if r.kinds().contains(&apps::KIND) {
                system::SYSTEMS.to_vec()
            } else {
                Vec::new()
            },
            on: !self.settings().hub.off.contains(&r.id),
            added,
            browser: r
                .search
                .iter()
                .find(|s| s.browser)
                .map(|s| recipe::paged(&s.url, 1))
                .unwrap_or_default(),
            page: r.search.iter().any(|s| s.html.is_some()),
            changed: added && self.0.hub.lock().changed.contains(&r.id),
            addon: String::new(),
        }
    }

    fn addon_info(&self, a: AddonInfo) -> SourceInfo {
        let id = format!("{PREFIX}{}", a.id);
        SourceInfo {
            name: a.name,
            home: a.home,
            hosts: a.hosts,
            kinds: recipe::KINDS
                .into_iter()
                .filter(|k| a.kinds.iter().any(|own| own == k))
                .collect(),
            systems: Vec::new(),
            on: !self.settings().hub.off.contains(&id),
            added: false,
            browser: String::new(),
            page: false,
            changed: false,
            addon: a.id,
            id,
        }
    }

    fn shop_info(&self, s: &Shop) -> SourceInfo {
        SourceInfo {
            id: s.id.into(),
            name: s.name.into(),
            home: s.home.into(),
            hosts: s.hosts.iter().map(|h| h.to_string()).collect(),
            kinds: vec![apps::KIND],
            systems: vec![s.system],
            on: !self.settings().hub.off.iter().any(|o| o == s.id),
            added: false,
            browser: String::new(),
            page: false,
            changed: false,
            addon: String::new(),
        }
    }

    pub fn hub_sources(&self) -> Vec<SourceInfo> {
        let added = self.added_sources();
        built_in()
            .iter()
            .map(|r| self.source_info(r, false))
            .chain(apps::SHOPS.iter().map(|s| self.shop_info(s)))
            .chain(added.iter().map(|r| self.source_info(r, true)))
            .chain(
                self.addons()
                    .into_iter()
                    .filter(|a| a.on && !a.kinds.is_empty())
                    .map(|a| self.addon_info(a)),
            )
            .collect()
    }

    /// Asks one address for JSON or text, without cookies and without leaving `allowed`; also
    /// says where the answer came from in the end.
    async fn hub_get(
        &self,
        url: &Url,
        max: usize,
        allowed: impl Fn(&Url) -> bool + Send + Sync + 'static,
    ) -> Result<(Url, Vec<u8>)> {
        let ask = Ask {
            max,
            ..Default::default()
        };
        self.hub_ask(url, ask, allowed).await
    }

    async fn hub_ask(
        &self,
        url: &Url,
        ask: Ask,
        allowed: impl Fn(&Url) -> bool + Send + Sync + 'static,
    ) -> Result<(Url, Vec<u8>)> {
        let max = ask.max;
        if !allowed(url) {
            bail!(NOT_A_SOURCE);
        }
        let mut b = reqwest::Client::builder()
            .user_agent(OWN_NAME)
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(30))
            .timeout(ask.within)
            .redirect(reqwest::redirect::Policy::custom(move |a| {
                if a.previous().len() < 5 && allowed(a.url()) {
                    a.follow()
                } else {
                    a.stop()
                }
            }));
        if let Some(proxy) = self.proxy_url_for(url.as_str()) {
            b = b.proxy(reqwest::Proxy::all(&proxy)?);
        }
        let client = b.build()?;
        let mut req = match &ask.body {
            Some(body) => client.post(url.clone()).json(body),
            None => client.get(url.clone()),
        };
        if ask.packed {
            req = req.header(reqwest::header::ACCEPT_ENCODING, "gzip");
        }
        let resp = req.send().await.map_err(|_| anyhow!(SILENT))?;
        let header = |name: &str| resp.headers().get(name).and_then(|v| v.to_str().ok());
        // GitHub says "forbidden" when it means "too often".
        let spent = header("x-ratelimit-remaining") == Some("0") || header("retry-after").is_some();
        match resp.status().as_u16() {
            200..=299 => {}
            429 | 503 => bail!(BUSY),
            403 if spent => bail!(BUSY),
            401 | 403 | 407 | 451 => bail!(CLOSED),
            404 | 410 => bail!(MISSING),
            _ => bail!(SILENT),
        }
        let gzip = header("content-encoding") == Some("gzip");
        let from = resp.url().clone();
        let mut body = Vec::new();
        let mut parts = resp.bytes_stream();
        while let Some(part) = parts.next().await {
            let part = part.map_err(|_| anyhow!(SILENT))?;
            if body.len() + part.len() > max {
                bail!(SILENT);
            }
            body.extend_from_slice(&part);
        }
        if gzip {
            body = tokio::task::spawn_blocking(move || unpack(&body, max))
                .await
                .map_err(|_| anyhow!(SILENT))??;
        }
        Ok((from, body))
    }

    async fn hub_answer(&self, r: &Recipe, url: &Url) -> Result<Value> {
        let (from, body) = self.hub_page(r, url).await?;
        read_apart(body, from).await
    }

    /// The answer of one search: of a web page only what the source reads of it.
    async fn search_answer(&self, r: &Recipe, s: &recipe::Search, url: &Url) -> Result<Value> {
        let Some(rule) = s.html.clone() else {
            return self.hub_answer(r, url).await;
        };
        let (from, body) = match self.hub_page(r, url).await {
            Ok(p) => p,
            // How some sites say that they found nothing.
            Err(e) if e.to_string() == MISSING => return Ok(Value::Null),
            Err(e) => return Err(e),
        };
        apart(move || Ok(page::read(&page::decode(&body)?, &from, &rule))).await?
    }

    /// The list of a work's files, from its own page where the source reads pages.
    async fn files_answer(&self, r: &Recipe, url: &Url) -> Result<Value> {
        if !r.search.iter().any(|s| s.html.is_some()) {
            return self.hub_answer(r, url).await;
        }
        if let Some(file) = page::direct(url) {
            return Ok(file);
        }
        let (from, body) = self.hub_page(r, url).await?;
        apart(move || Ok(page::files(&page::decode(&body)?, &from))).await?
    }

    async fn hub_page(&self, r: &Recipe, url: &Url) -> Result<(Url, Vec<u8>)> {
        // One that came in a package keeps to the rules for packages.
        if let Some(id) = r.id.strip_prefix(PREFIX) {
            let ask = net::Ask::get(url.clone(), MAX_ANSWER);
            let mut reply = self.addon_ask(id, &r.hosts, ask).await?;
            return match reply.status {
                200..=299 => {
                    let from = reply.url.take().unwrap_or_else(|| url.clone());
                    if !r.search.iter().any(|s| s.html.is_some()) {
                        return Ok((from, reply.body));
                    }
                    // Only the header may say in which encoding a page is.
                    let body = apart(move || net::text(&reply).into_bytes()).await?;
                    Ok((from, body))
                }
                404 | 410 => bail!(MISSING),
                s => bail!(refusal(s).unwrap_or(SILENT)),
            };
        }
        let own = r.clone();
        self.hub_get(url, MAX_ANSWER, move |u| own.may_ask(u)).await
    }

    /// Keeps count of what a page source doesn't find. After a few searches it is asked for the
    /// word that found something when it was learned: a site that has changed finds that no
    /// more either.
    async fn watch_page(&self, r: &Recipe, s: &recipe::Search, kind: &str, words: &str, any: bool) {
        let Some(rule) = &s.html else { return };
        {
            let mut hub = self.0.hub.lock();
            if any {
                hub.misses.remove(&r.id);
                hub.changed.remove(&r.id);
                return;
            }
            if s.local {
                hub.changed.insert(r.id.clone());
                return;
            }
            let misses = hub.misses.entry(r.id.clone()).or_default();
            misses.insert(plain(words));
            if misses.len() < MISSES || rule.word.is_empty() {
                return;
            }
            misses.clear();
        }
        let Some(url) = search_url(s, kind, &rule.word, 1) else {
            return;
        };
        // No answer says nothing about the page.
        if let Ok(answer) = self.search_answer(r, s, &url).await
            && read_results(r, s, kind, &answer).is_ok_and(|f| f.is_empty())
        {
            self.0.hub.lock().changed.insert(r.id.clone());
        }
    }

    /// The add-on behind a source, if it finds works with code.
    fn coded_addon(&self, source: &str) -> Result<Option<AddonInfo>> {
        let Some(id) = source.strip_prefix(PREFIX) else {
            return Ok(None);
        };
        let info = self.addons().into_iter().find(|a| a.id == id && a.on);
        let info = info.ok_or_else(|| anyhow!(crate::addons::OFF))?;
        Ok(Some(info).filter(|a| a.coded))
    }

    /// One page of what a source has for these words.
    pub async fn hub_search(
        &self,
        source: &str,
        kind: &str,
        query: &str,
        page: usize,
        for_system: &str,
    ) -> Result<Vec<Found>> {
        self.hub_look_at(source, kind, query, page, for_system, None)
            .await
    }

    /// The same, or with `since` for a followed topic: the newest works first where the source
    /// can say which they are, and a list that is searched here whole, words or not.
    async fn hub_look_at(
        &self,
        source: &str,
        kind: &str,
        query: &str,
        page: usize,
        for_system: &str,
        since: Option<i64>,
    ) -> Result<Vec<Found>> {
        let found = self
            .search_in(source, kind, query, page, for_system, since)
            .await;
        // Of a followed topic that only means that there is nothing new.
        let nothing = |e: &&anyhow::Error| since.is_some() && e.to_string() == MISSING;
        self.recipe_ended(source, found.as_ref().err().filter(|e| !nothing(e)));
        found
    }

    /// Keeps how it went with an add-on that has no code; one with code does so itself.
    fn recipe_ended(&self, source: &str, error: Option<&anyhow::Error>) {
        if let Some(id) = source.strip_prefix(PREFIX)
            && matches!(self.coded_addon(source), Ok(None))
        {
            self.addon_ended(id, error);
        }
    }

    async fn search_in(
        &self,
        source: &str,
        kind: &str,
        query: &str,
        page: usize,
        for_system: &str,
        since: Option<i64>,
    ) -> Result<Vec<Found>> {
        let words = plain_words(query);
        if words.is_empty() || self.settings().hub.off.iter().any(|o| o == source) {
            return Ok(Vec::new());
        }
        if let Some(shop) = shop(source) {
            return self.shop_search(shop, &words, page).await;
        }
        if let Some(info) = self.coded_addon(source)? {
            if !info.kinds.iter().any(|k| k == kind) {
                return Ok(Vec::new());
            }
            let asked = serde_json::json!({ "kind": kind, "words": words, "page": page });
            // New words don't wait for the answers to the old ones.
            let newer = page == 1 && since.is_none();
            let answer = self.addon_call(&info.id, "search", vec![asked], newer);
            let answer = answer.await?;
            return Ok(works::works(&info, kind, &answer, &mut |line| {
                self.addon_note(&info.id, line)
            }));
        }
        let r = self.source(source)?;
        let mut all = Vec::new();
        for s in r
            .search
            .iter()
            .filter(|s| s.kinds.contains_key(kind) && !s.browser)
        {
            let newest = since.and_then(|t| recipe::newest(s, &words, t));
            let s = newest.as_ref().unwrap_or(s);
            // A site that doesn't show its later pages has none here.
            if s.html.is_some() && page > 1 && search_url(s, kind, &words, page).is_none() {
                continue;
            }
            let url = search_url(s, kind, &words, page).context(NOT_A_SOURCE)?;
            let mut tries = 0;
            // A site that says "too busy" often answers a moment later.
            let found = loop {
                let answer = self.search_answer(&r, s, &url).await;
                let found = answer.and_then(|a| read_results(&r, s, kind, &a));
                if let (Ok(f), 1) = (&found, page) {
                    self.watch_page(&r, s, kind, &words, !f.is_empty()).await;
                }
                match found.map(|f| {
                    if s.local && since.is_none() {
                        matching(&r, f, &words, page)
                    } else {
                        f
                    }
                }) {
                    Err(e) if e.to_string() == BUSY && tries < 3 => {
                        tries += 1;
                        tokio::time::sleep(Duration::from_secs(tries * 2)).await;
                    }
                    other => break other?,
                }
            };
            all.extend(found);
        }
        if source.starts_with(PREFIX) {
            for f in &mut all {
                works::own_pictures(f, &r.hosts);
                f.own
                    .retain(|f| !works::is_program(&f.name) && !works::is_program(&f.url));
            }
            all.retain(|f| !works::is_program(&f.file) && !works::is_program(&f.file_name));
        }
        if kind == apps::KIND {
            for f in &mut all {
                f.system = for_system.into();
                f.own = system::arrange(std::mem::take(&mut f.own), for_system, &f.title);
            }
        }
        Ok(all)
    }

    /// The files of a work, and what its source only tells when it is opened.
    pub async fn hub_files(&self, found: &Found) -> Result<Opened> {
        let opened = self.files_of(found).await;
        self.recipe_ended(&found.source, opened.as_ref().err());
        opened
    }

    async fn files_of(&self, found: &Found) -> Result<Opened> {
        if !found.own.is_empty() {
            return Ok(Opened {
                files: found.own.clone(),
                ..Default::default()
            });
        }
        if let Some(shop) = shop(&found.source) {
            return self.shop_files(shop, found).await;
        }
        if let Some(info) = self.coded_addon(&found.source)? {
            let work = works::as_given(found);
            let answer = self.addon_call(&info.id, "files", vec![work], false);
            let answer = answer.await?;
            return Ok(Opened {
                files: works::files(&found.kind, &answer, &mut |line| {
                    self.addon_note(&info.id, line)
                }),
                ..Default::default()
            });
        }
        let r = self.source(&found.source)?;
        let program = found.kind == apps::KIND;
        let mut files = if found.files.is_empty() {
            vec![FoundFile {
                name: Some(found.file_name.clone())
                    .filter(|n| !program || !n.is_empty())
                    .or_else(|| pick::last_part(&found.file))
                    .unwrap_or_default(),
                url: found.file.clone(),
                size: found.size,
                seconds: found.seconds,
                height: found.height,
                original: true,
                best: true,
                ..Default::default()
            }]
        } else {
            let url = Url::parse(&found.files)?;
            match self.files_answer(&r, &url).await {
                Ok(answer) => read_files(&r, &found.kind, &answer),
                // A project that never published a file has no page for them.
                Err(e) if program && e.to_string() == MISSING => Vec::new(),
                Err(e) => return Err(e),
            }
        };
        if program {
            files = system::arrange(files, &found.system, &found.title);
        }
        if found.source.starts_with(PREFIX) {
            files.retain(|f| !works::is_program(&f.name) && !works::is_program(&f.url));
        }
        Ok(Opened {
            files,
            ..Default::default()
        })
    }

    /// Downloads files of a work; several go into a folder of their own.
    pub fn hub_download(
        &self,
        found: &Found,
        files: &[FoundFile],
        mode: StartMode,
    ) -> Result<Vec<DownloadItem>> {
        self.add_items(self.hub_items(found, files), mode)
    }

    fn hub_items(&self, found: &Found, files: &[FoundFile]) -> Vec<NewItem> {
        let category = match found.kind.as_str() {
            "video" => "video",
            "picture" => "images",
            "audio" => "music",
            apps::KIND => "programs",
            _ => "documents",
        };
        let folder = (files.len() > 1)
            .then(|| {
                pick::no_path(&found.title)
                    .chars()
                    .take(80)
                    .collect::<String>()
            })
            .map(|n| sanitize_name(&n))
            .filter(|n| !n.is_empty() && n != "." && n != "..")
            .map(|n| self.resolve_save_dir(&self.settings(), category).join(n));
        // One film or book is called what it is, not "cops_512kb.mp4". A track keeps its own name.
        let program = found.kind == apps::KIND;
        // A site whose pages were read under ADM's own name gives its files to that name; one that
        // looks out for robots turns a program away that calls itself a browser.
        let page = |s: &recipe::Search| s.html.is_some();
        let page = self
            .source(&found.source)
            .is_ok_and(|r| r.search.iter().any(page))
            || found.source.starts_with(PREFIX);
        let named = |f: &FoundFile| {
            // A program keeps the name its maker gave it; when none is known the server says it.
            if program {
                return pick::last_part(&f.name).filter(|n| system::is_program(n));
            }
            let sort = pick::ending(&f.name).unwrap_or_default();
            Some(pick::name_for(&found.title, &f.url, &sort))
                .filter(|n| files.len() == 1 && found.kind != "audio" && !n.is_empty())
                .or_else(|| pick::last_part(&f.name))
        };
        files
            .iter()
            .filter(|f| Url::parse(&f.url).is_ok_and(|u| open_address(&u)))
            .map(|f| NewItem {
                url: f.url.clone(),
                file_name: named(f)
                    .map(|n| sanitize_name(&n))
                    .filter(|n| !n.is_empty()),
                save_dir: folder.clone(),
                category: (program || folder.is_some()).then(|| category.into()),
                description: credit(found),
                size: f.size,
                checksum: Some(checksum(&f.checksum)).filter(|c| !c.is_empty()),
                referer: Some(found.page.clone()).filter(|p| !p.is_empty()),
                // A browser gets a "your download starts soon" page from some makers (VLC).
                user_agent: ((program || page) && !f.browser).then(|| OWN_NAME.into()),
                ..Default::default()
            })
            .collect()
    }

    /// Reads a recipe, or finds out what an address is, to show before anything is added.
    pub async fn hub_check_source(&self, input: &str) -> Result<Checked> {
        let input = input.trim();
        if input.starts_with('{') && !input.starts_with("{query}") {
            return self.offer_text(input).map(Checked::Ready);
        }
        if input.is_empty() || input.contains(char::is_whitespace) {
            bail!(NOT_A_SOURCE);
        }
        let address = match input.split_once("://") {
            Some(("https" | "http", rest)) => format!("https://{rest}"),
            Some(_) => bail!(NOT_A_SOURCE),
            None => format!("https://{input}"),
        };
        let address = address.replace("{searchTerms}", "{query}");
        let whole = trial(&address)?;
        if !open_address(&whole) {
            bail!(HOME);
        }
        let (from, body) = match self.hub_get(&whole, MAX_ANSWER, open_address).await {
            Ok(p) => p,
            // Its search can still be opened in the browser.
            Err(e) if e.to_string() == CLOSED => {
                let template = if address.contains("{query}") {
                    Some(address)
                } else {
                    find::page_template(&address).map(|(t, _)| t)
                };
                let lesson = learn::in_browser(&template.ok_or(e)?)?;
                let offers = vec![self.keep_draft(*lesson)?];
                return Ok(Checked::Lists { offers });
            }
            Err(e) => return Err(e),
        };
        // What was typed names the word; where it led to names the site.
        let own = if from == whole || address.contains("{query}") {
            address
        } else {
            from.to_string()
        };
        if feed::is_markup(&body) {
            // Looked at more closely in a moment.
            self.0
                .hub
                .lock()
                .keep_page(&from, &(from.clone(), body.clone()));
            return self.check_markup(&own, &from, &body).await;
        }
        let text = String::from_utf8(body).map_err(|_| anyhow!(NOT_A_SOURCE))?;
        let answer = read_apart(text.clone().into_bytes(), from)
            .await
            .map_err(|_| anyhow!(PAGE_ONLY))?;
        if answer.get("hosts").is_some() && answer.get("search").is_some() {
            return self.offer_text(&text).map(Checked::Ready);
        }
        let url = search_address(&own).ok_or_else(|| anyhow!(NO_WORD))?;
        self.sample(&url, &answer)
    }

    async fn check_markup(&self, own: &str, from: &Url, body: &[u8]) -> Result<Checked> {
        let (own_body, own_from) = (body.to_vec(), from.clone());
        let feed = tokio::task::spawn_blocking(move || find::as_feed(&own_body, &own_from))
            .await
            .map_err(|_| anyhow!(SILENT))?;
        if let Some(feed) = feed {
            let name = feed["title"].as_str().unwrap_or_default();
            // A search somebody made shows best how to search; its title is the word's.
            if let Some(url) = find::feed_template(own) {
                return self.offer_feed("", &url, &feed);
            }
            let search = feed["search"].as_str().unwrap_or_default();
            if let Some(d) = self.described(search).await {
                // A search that doesn't answer leaves the catalog itself.
                if let Ok(c) = self.check_described(&d, name).await {
                    return Ok(c);
                }
            }
            let shelves = find::shelves(&feed);
            if !shelves.is_empty() {
                return Ok(Checked::Choose { choices: shelves });
            }
            return self.offer_feed(name, own, &feed);
        }
        if let Some(d) = feed::open_search(body, from) {
            return self.check_described(&d, "").await;
        }
        // Somebody's own search is what they want, whatever feeds the page names beside it.
        let searched = own.contains("{query}") || find::page_template(own).is_some();
        if searched {
            match self.check_page(own).await {
                Err(e) if e.to_string() == PAGE_ONLY => {}
                done => return done,
            }
        }
        let (mut choices, search) = find::page_links(&feed::decode(body), from);
        if let Some(d) = self
            .described(search.as_ref().map_or("", Url::as_str))
            .await
        {
            choices.insert(
                0,
                find::Choice {
                    name: d.name,
                    url: d.url,
                },
            );
        }
        let (html, at) = (body.to_vec(), from.clone());
        let (own_search, lists) = apart(move || {
            let html = page::decode(&html)?;
            let s = page::Searched {
                html: &html,
                url: &at,
                word: "",
            };
            anyhow::Ok((page::searches(&html, &at), !page::biggest(s).is_empty()))
        })
        .await??;
        if choices.is_empty() {
            // Without a search and a list the site needn't be asked again.
            if searched || (!lists && own_search.is_empty()) {
                bail!(PAGE_ONLY);
            }
            return self.check_page(own).await;
        }
        // The feeds, and the site's own search beside them; the window names it.
        if let Some(url) = own_search.into_iter().next().filter(|_| !searched) {
            choices.push(find::Choice {
                name: String::new(),
                url,
            });
        }
        Ok(Checked::Choose { choices })
    }

    /// A web page that names no feed: its search, or else the list on it.
    async fn check_page(&self, address: &str) -> Result<Checked> {
        let hint = |page_only| Hint {
            address: address.into(),
            page_only,
            ..Hint::default()
        };
        let mut looked = self.hub_look(&hint(false)).await?;
        if matches!(looked, Looked::NoSearch) {
            looked = self.hub_look(&hint(true)).await?;
        }
        match looked {
            Looked::Found { offers } | Looked::Closed { offers } | Looked::Drawn { offers } => {
                Ok(Checked::Lists { offers })
            }
            Looked::NoSearch | Looked::NoList { .. } => bail!(PAGE_ONLY),
        }
    }

    /// Looks at a site as a source; nothing is added.
    pub async fn hub_look(&self, hint: &Hint) -> Result<Looked> {
        let ask = |url: Url| {
            let core = self.clone();
            async move {
                if let Some(known) = core.0.hub.lock().page(&url) {
                    return Ok(known);
                }
                let ask = Ask {
                    within: Duration::from_secs(15),
                    ..Ask::default()
                };
                let page = core.hub_ask(&url, ask, open_address).await?;
                core.0.hub.lock().keep_page(&url, &page);
                Ok(page)
            }
        };
        let offers = |all: Vec<Lesson>| -> Result<Vec<LearnedSource>> {
            all.into_iter().map(|l| self.keep_draft(l)).collect()
        };
        // The browser waits no longer than this for it.
        let learned = tokio::time::timeout(LOOK, learn::learn(ask, hint));
        Ok(match learned.await.map_err(|_| anyhow!(SILENT))?? {
            Learned::Found(all) => Looked::Found {
                offers: offers(all)?,
            },
            Learned::NoSearch => Looked::NoSearch,
            Learned::NoList { at } => Looked::NoList { at },
            Learned::Closed(l) => Looked::Closed {
                offers: offers(vec![*l])?,
            },
            Learned::Drawn(l) => Looked::Drawn {
                offers: offers(vec![*l])?,
            },
        })
    }

    /// A lesson as a source of this user: one that asks the same address is changed, and keeps
    /// what the user made of it.
    fn keep_draft(&self, lesson: Lesson) -> Result<LearnedSource> {
        let Lesson {
            mut recipe,
            examples,
            files,
        } = lesson;
        let mut own = self.added_sources();
        // The very same address before one that is only written differently.
        own.sort_by_key(|r| r.search[0].url != recipe.search[0].url);
        let old = own.into_iter().find(|r| takes_the_place(&recipe, r));
        let again = old.is_some();
        match old {
            Some(old) => {
                recipe.id = old.id;
                recipe.name = old.name;
                recipe.search[0].kinds = old.search[0].kinds.clone();
            }
            None => recipe = renamed(recipe, &self.taken_ids()),
        }
        let draft = uuid::Uuid::new_v4().to_string();
        let offered = self.offer(&recipe)?;
        let s = &recipe.search[0];
        let local = s.local;
        let word = s.html.as_ref().map_or("", |h| &h.word);
        let kind = s.kinds.keys().next().map_or("", |k| k);
        let at = search_url(s, kind, word, 1).filter(|_| s.html.is_some());
        let at = at.map(String::from).unwrap_or_default();
        let mut hub = self.0.hub.lock();
        if hub.drafts.len() >= DRAFTS {
            hub.drafts.remove(0);
        }
        hub.drafts.push((draft.clone(), recipe));
        Ok(LearnedSource {
            draft,
            source: offered.source,
            recipe: offered.recipe,
            examples,
            at,
            files,
            local,
            again,
        })
    }

    /// Adds a source that was learned here. Only the draft's name comes from outside.
    pub fn hub_add_draft(&self, draft: &str) -> Result<SourceInfo> {
        let recipe = {
            let hub = self.0.hub.lock();
            let own = hub.drafts.iter().find(|(id, _)| id == draft);
            own.map(|(_, r)| r.clone())
                .ok_or_else(|| anyhow!(NO_DRAFT))?
        };
        // Another source may have got this id since.
        let free = |all: &[Recipe]| {
            let same = |r: &Recipe| r.id != recipe.id || takes_the_place(&recipe, r);
            all.iter().all(same)
        };
        let recipe = if free(&self.added_sources()) {
            recipe
        } else {
            renamed(recipe, &self.taken_ids())
        };
        self.hub_add_source(&serde_json::to_string(&recipe)?)?;
        self.0.hub.lock().drafts.retain(|(id, _)| id != draft);
        Ok(self.source_info(&recipe, true))
    }

    /// The source that asks the site of this address, the user's own ones first. Asks nobody.
    pub fn hub_has(&self, address: &str) -> Option<SourceInfo> {
        let url = Url::parse(&address.replacen("http://", "https://", 1)).ok()?;
        let own = self.added_sources();
        let own = own.iter().find(|r| r.may_ask(&url));
        own.map(|r| self.source_info(r, true)).or_else(|| {
            let r = built_in().iter().find(|r| r.may_ask(&url))?;
            Some(self.source_info(r, false))
        })
    }

    /// A site's own description of its search, if it has one that a program can use.
    async fn described(&self, address: &str) -> Option<feed::Described> {
        if address.contains("{query}") {
            // The search itself, not a page about it.
            return Some(feed::Described {
                name: String::new(),
                url: address.into(),
            });
        }
        let url = Url::parse(address).ok()?;
        let (from, body) = self.hub_get(&url, MAX_RECIPE, open_address).await.ok()?;
        feed::open_search(&body, &from)
    }

    /// Tries a described search with a word, for what its answers look like.
    async fn check_described(&self, d: &feed::Described, name: &str) -> Result<Checked> {
        let name = if name.is_empty() { &d.name } else { name };
        let url = trial(&d.url)?;
        let (from, body) = self.hub_get(&url, MAX_ANSWER, open_address).await?;
        let markup = feed::is_markup(&body);
        let answer = read_apart(body, from).await?;
        if markup {
            self.offer_feed(name, &d.url, &answer)
        } else {
            self.sample(&d.url, &answer)
        }
    }

    /// The user's own source that asks this address already, as they have it.
    fn known(&self, url: &str) -> Result<Option<Checked>> {
        let all = self.added_sources();
        let own = all.iter().find(|r| r.search.iter().any(|s| s.url == url));
        own.map(|r| self.offer(r).map(Checked::Known)).transpose()
    }

    fn offer_feed(&self, name: &str, url: &str, feed: &Value) -> Result<Checked> {
        if let Some(known) = self.known(url)? {
            return Ok(known);
        }
        if find::has_no_files(feed) {
            bail!(NO_FILES);
        }
        let r = find::feed_recipe(name, url, feed).ok_or_else(|| anyhow!(NOT_A_SOURCE))?;
        self.offer(&renamed(r, &self.taken_ids()))
            .map(Checked::Ready)
    }

    fn sample(&self, url: &str, answer: &Value) -> Result<Checked> {
        if let Some(known) = self.known(url)? {
            return Ok(known);
        }
        let lists = find::lists(answer);
        let at = Url::parse(&url.replace(['{', '}'], "")).map_err(|_| anyhow!(NOT_A_SOURCE))?;
        if lists.is_empty() {
            bail!(PAGE_ONLY);
        }
        let host = at.host_str().unwrap_or_default();
        Ok(Checked::Map(Sample {
            id: find::free_id(&find::site(&at), &self.taken_ids()),
            name: find::site(&at),
            home: format!("https://{host}"),
            host: host.strip_prefix("www.").unwrap_or(host).to_string(),
            url: url.into(),
            lists,
        }))
    }

    fn offer(&self, r: &Recipe) -> Result<Offered> {
        r.check().map_err(|e| anyhow!("{NOT_A_SOURCE}: {e}"))?;
        Ok(Offered {
            source: self.source_info(r, true),
            recipe: serde_json::to_string(r)?,
        })
    }

    /// Offers recipes somebody wrote. One whose id another source has gets an id of its own, so
    /// adding it takes nothing away; one that is there already, word for word, keeps it.
    fn offer_all(&self, texts: &[String]) -> Result<Vec<Offered>> {
        let added = self.added_sources();
        let mut taken = self.taken_ids();
        let mut offers = Vec::new();
        for text in texts {
            if text.len() > MAX_RECIPE {
                bail!(NOT_A_SOURCE);
            }
            let r = Recipe::parse(text).map_err(|e| anyhow!("{NOT_A_SOURCE}: {e}"))?;
            let r = if added.contains(&r) {
                r
            } else {
                renamed(r, &taken)
            };
            taken.push(r.id.clone());
            offers.push(self.offer(&r)?);
        }
        Ok(offers)
    }

    fn offer_text(&self, text: &str) -> Result<Offered> {
        let mut all = self.offer_all(&[text.to_string()])?;
        all.pop().ok_or_else(|| anyhow!(NOT_A_SOURCE))
    }

    /// Searches with a recipe that isn't added; its site gets these words and no other does.
    pub async fn hub_try_source(&self, recipe: &str, words: &str) -> Result<Tried> {
        let r = Recipe::parse(recipe).map_err(|e| anyhow!("{NOT_A_SOURCE}: {e}"))?;
        let words = plain_words(words);
        let mut tried = Tried {
            found: Vec::new(),
            seen: 0,
            files: 0,
            lists: Vec::new(),
        };
        for s in &r.search {
            if s.browser || (words.is_empty() && !s.local) {
                continue;
            }
            for kind in s.kinds.keys() {
                let url = search_url(s, kind, &words, 1).context(NOT_A_SOURCE)?;
                let answer = self.search_answer(&r, s, &url).await?;
                let seen = at(&answer, &s.list)
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
                tried.seen = tried.seen.max(seen);
                if tried.lists.is_empty() && s.html.is_none() {
                    tried.lists = find::lists(&answer);
                }
                let found = read_results(&r, s, kind, &answer)?;
                tried.found = if s.local {
                    matching(&r, found, &words, 1)
                } else {
                    found
                };
                // Catalogs put shelves between the works; one work with files shows that it works.
                for f in tried.found.iter().take(4) {
                    tried.files = match (f.own.len(), Url::parse(&f.files)) {
                        (0, Ok(list)) => match self.files_answer(&r, &list).await {
                            Ok(answer) => read_files(&r, kind, &answer).len(),
                            Err(_) => 0,
                        },
                        (n, _) => n.max(1),
                    };
                    if tried.files > 0 {
                        break;
                    }
                }
                if !tried.found.is_empty() {
                    return Ok(tried);
                }
            }
        }
        Ok(tried)
    }

    /// Sites the pictures of a source's works are on, besides its own: what one search shows.
    pub(crate) async fn hub_picture_sites(&self, r: &Recipe) -> Vec<String> {
        let mut sites: Vec<String> = Vec::new();
        for s in r.search.iter().filter(|s| !s.browser) {
            if s.item.thumb.is_empty() && s.html.is_none() {
                continue;
            }
            let word = s.html.as_ref().map_or("", |h| &h.word);
            let word = if word.is_empty() { TRIAL } else { word };
            for kind in s.kinds.keys() {
                let Some(url) = search_url(s, kind, word, 1) else {
                    continue;
                };
                let answer = self.search_answer(r, s, &url).await;
                let found = answer.and_then(|a| read_results(r, s, kind, &a));
                for f in found.unwrap_or_default() {
                    let Ok(u) = Url::parse(&f.thumb) else {
                        continue;
                    };
                    let host = u.host_str().unwrap_or_default().to_string();
                    if !r.may_ask(&u) && !host.is_empty() && !sites.contains(&host) {
                        sites.push(host);
                    }
                }
            }
        }
        sites
    }

    /// An added source as text, to change it.
    pub fn hub_recipe(&self, id: &str) -> Result<String> {
        let all = self.added_sources();
        let r = all.iter().find(|r| r.id == id);
        Ok(serde_json::to_string(
            r.ok_or_else(|| anyhow!(NOT_A_SOURCE))?,
        )?)
    }

    /// Every added source as one text.
    pub fn hub_export_sources(&self) -> Result<String> {
        Ok(serde_json::to_string_pretty(&self.added_sources())?)
    }

    /// Reads such a text, to show which sites its sources ask before they are added.
    pub fn hub_read_sources(&self, text: &str) -> Result<Vec<Offered>> {
        let bad = |e: serde_json::Error| anyhow!("{NOT_A_SOURCE}: {e}");
        let all: Vec<Value> = match serde_json::from_str(text).map_err(bad)? {
            Value::Array(l) => l,
            one => vec![one],
        };
        if all.is_empty() || all.len() > MAX_ADDED {
            bail!(NOT_A_SOURCE);
        }
        let texts: Vec<String> = all.iter().map(Value::to_string).collect();
        self.offer_all(&texts)
    }

    /// Adds a recipe. One with the same id is replaced where it is, and stays on or off.
    pub fn hub_add_source(&self, recipe: &str) -> Result<()> {
        let r = Recipe::parse(recipe).map_err(|e| anyhow!("{NOT_A_SOURCE}: {e}"))?;
        if own_ids().contains(&r.id) {
            bail!(TAKEN);
        }
        let mut all = self.added_sources();
        {
            let mut hub = self.0.hub.lock();
            hub.changed.remove(&r.id);
            hub.misses.remove(&r.id);
        }
        if let Some(old) = all.iter_mut().find(|x| x.id == r.id) {
            *old = r;
            return self.keep_sources(&all);
        }
        if all.len() >= MAX_ADDED {
            bail!("too many sources");
        }
        let id = r.id.clone();
        all.push(r);
        self.keep_sources(&all)?;
        self.hub_set_source(&id, true)
    }

    pub fn hub_remove_source(&self, id: &str) -> Result<()> {
        let mut all = self.added_sources();
        all.retain(|x| x.id != id);
        self.keep_sources(&all)?;
        self.hub_set_source(id, true)
    }

    pub fn hub_set_source(&self, id: &str, on: bool) -> Result<()> {
        let mut off = self.settings().hub.off;
        off.retain(|x| x != id);
        if !on {
            off.push(id.into());
        }
        self.update_settings(&serde_json::json!({ "hub": { "off": off } }))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
