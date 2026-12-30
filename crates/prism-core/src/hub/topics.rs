//! Followed topics: a search of Discover that is asked again now and then, and what is new
//! downloads by itself. What was there from the start is only noted.

use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{
    BUSY, Found, FoundFile, License, MISSING, NO_FILES, NOT_A_SOURCE, SourceInfo, apps, pick,
    plain, plain_words, recipe,
};
use crate::addons::works;
use crate::events::CoreEvent;
use crate::manager::{Core, StartMode};
use crate::model::{ItemKind, Timestamp, now_ms};
use crate::transcripts::fold;

/// This topic is followed already.
pub const THERE: &str = "topic-there";
pub const MANY: &str = "topic-many";
/// The work may not be used commercially, and the topic asks for that.
pub const NOT_FREE: &str = "topic-license";

const HOUR: i64 = 60 * 60 * 1000;
const DAY: i64 = 24 * HOUR;
const EVERY: i64 = 6 * HOUR;
/// When no source answered: the computer is without a network, most likely.
const AGAIN: i64 = HOUR / 2;
const MAX_TOPICS: usize = 50;
const MAX_WAITING: usize = 50;
/// Pages looked back in a list that has the newest first, when nothing known shows up.
const BACK: usize = 3;
/// Pages in which a list without an order must come to its end.
const WHOLE: usize = 6;
/// A list of which only one page can be read is whole with fewer results than this.
const SHORT: usize = 10;
/// Works remembered of a source, in order and without one.
const REMEMBER: usize = 300;
const REMEMBER_ALL: usize = 5000;
/// Sites list some works a few days late.
const LATE: i64 = 7 * DAY;
/// Files of one work whose size is asked for.
const ASK_SIZES: usize = 20;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Topic {
    pub id: String,
    pub words: String,
    pub kind: String,
    /// Only works that may be used commercially.
    pub commercial: bool,
    /// Works a day, and bytes a work (0: as large as it likes).
    pub per_day: u32,
    pub max_bytes: u64,
    pub paused: bool,
    pub added_at: Timestamp,
    pub checked_at: Option<Timestamp>,
    pub next_at: Timestamp,
    pub taken: u32,
    pub last_title: Option<String>,
    /// When the works of the last day came.
    pub taken_at: Vec<Timestamp>,
    /// New works nobody has decided about yet; ADM may be closed, or the topic paused, before.
    pub arriving: Vec<Arriving>,
    pub waiting: Vec<Waiting>,
    pub sources: BTreeMap<String, Seen>,
    /// The names of the works seen, and what was downloaded or put away.
    pub names: Vec<String>,
    pub got: Vec<String>,
    #[serde(skip)]
    pub looking: bool,
}

/// What is known of one source.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Seen {
    /// How it was asked: another way gives other works, which aren't new.
    pub way: String,
    pub base: bool,
    /// It can't tell what is new.
    pub blind: bool,
    pub known: Vec<String>,
    pub answered_at: Timestamp,
    pub silent_since: Option<Timestamp>,
}

/// A new work, and why it has to wait if that is known already.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Arriving {
    pub found: Found,
    pub why: String,
}

/// A work that didn't download by itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Waiting {
    pub key: String,
    /// `count`, `size`, `unknown` (its size), `name` (one is called the same), `files` (it has
    /// none that is known) or `silent`.
    pub why: String,
    pub found: Found,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopicInfo {
    pub id: String,
    pub words: String,
    pub kind: String,
    pub commercial: bool,
    pub per_day: u32,
    pub max_bytes: u64,
    pub paused: bool,
    pub looking: bool,
    pub checked_at: Option<Timestamp>,
    pub taken: u32,
    pub last_title: Option<String>,
    pub waiting: Vec<Waiting>,
    pub sources: Vec<TopicSource>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TopicSource {
    pub id: String,
    pub name: String,
    /// `new` (not looked at yet), `on`, `blind` or `silent`.
    pub state: &'static str,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TopicRequest {
    pub words: String,
    pub kind: String,
    pub commercial: bool,
    pub per_day: u32,
    pub max_bytes: u64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TopicChange {
    pub paused: Option<bool>,
    pub per_day: Option<u32>,
    pub max_bytes: Option<u64>,
}

/// What a look brought.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Came {
    pub taken: usize,
    pub waiting: usize,
}

/// How a source can tell what is new.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Manner {
    /// It lists the newest first.
    Newest { paged: bool },
    /// It gives what came since a time.
    Since,
    /// Everything it has comes at once.
    Whole,
    /// In no order, page by page; what is new shows when all pages are known.
    Paged,
    /// In no order, and only one page.
    Single,
}

/// What a source had this time, the newest first where it says so.
struct Look {
    source: String,
    way: String,
    manner: Manner,
    found: Vec<Found>,
    blind: bool,
    /// The words were looked for in names and makers there, or here already.
    sure: bool,
}

/// How a work leaves [`Core::bring`].
enum Brought {
    Taken,
    Waits(&'static str),
    /// It is no work for this topic, or it is there already.
    Nothing,
    /// The topic was paused or removed meanwhile.
    Stopped,
}

fn short(parts: &[&str]) -> String {
    let sum = Sha256::digest(parts.join("\0"));
    sum[..8].iter().map(|b| format!("{b:02x}")).collect()
}

fn key(f: &Found) -> String {
    let own = [&f.id, &f.files, &f.file];
    let own = own.into_iter().find(|s| !s.is_empty());
    short(&[&f.source, own.map_or("", |s| s)])
}

fn letters(s: &str) -> String {
    let s = fold(s);
    s.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// The same work of another source has the same name and maker; without a maker the name says
/// something only within its source.
fn name(f: &Found) -> String {
    let maker = if f.by.is_empty() { &f.source } else { &f.by };
    short(&[&letters(&f.title), &letters(maker)])
}

/// The name within its source.
fn own_name(f: &Found) -> String {
    short(&[&f.source, &letters(&f.title), &letters(&f.by)])
}

fn says(f: &Found, more: &str, words: &str) -> bool {
    let text = format!("{} {} {} {more}", f.title, f.by, f.note);
    recipe::has_words(&fold(&text), &fold(words))
}

/// Puts what is newer before what was remembered.
fn remember(old: &mut Vec<String>, new: Vec<String>, most: usize) {
    let mut seen = HashSet::new();
    let all = new.into_iter().chain(std::mem::take(old));
    *old = all.filter(|k| seen.insert(k.clone())).take(most).collect();
}

/// The works of a look that weren't there before. `names` are the ones seen so far.
fn fresh(seen: &Seen, names: &HashSet<&String>, look: &Look) -> Vec<Found> {
    let known: HashSet<&String> = seen.known.iter().collect();
    let by_key: Vec<bool> = look.found.iter().map(|f| known.contains(&key(f))).collect();
    let by_name = || look.found.iter().map(|f| names.contains(&own_name(f)));
    // Not one known, but the names are: the site gives its files another address every time.
    let moved = !known.is_empty() && !by_key.contains(&true) && by_name().any(|k| k);
    let known: Vec<bool> = if moved { by_name().collect() } else { by_key };
    // Of a list in order, what stands below everything known is old: it moved up because
    // another work was deleted.
    let end = match (look.manner, known.iter().rposition(|k| *k)) {
        (Manner::Newest { .. }, Some(last)) => last,
        _ => known.len(),
    };
    let all = look.found.iter().zip(known).take(end);
    all.filter(|(_, k)| !k).map(|(f, _)| f.clone()).collect()
}

impl Topic {
    /// Notes what the sources have; what is new arrives, one of each source in turn.
    fn note(&mut self, looks: Vec<Look>, now: Timestamp) {
        let mut lists = Vec::new();
        let mut seen_names = Vec::new();
        let before: HashSet<&String> = self.names.iter().collect();
        for look in looks {
            let old = self.sources.remove(&look.source).unwrap_or_default();
            let mut seen = if old.way == look.way {
                old
            } else {
                Seen::default()
            };
            if seen.base {
                let new = fresh(&seen, &before, &look);
                // Many more at once than there ever were: the first look got an empty answer, or
                // half a list. Only a source that is asked for a time can be believed then.
                let burst = new.len() >= SHORT && new.len() > seen.known.len();
                let trusted = match look.manner {
                    Manner::Since => true,
                    Manner::Newest { .. } => !seen.known.is_empty(),
                    _ => false,
                };
                if !burst || trusted {
                    let own = |f: &Found| look.sure || says(f, "", &self.words);
                    let new: Vec<_> = new.into_iter().filter(own).collect();
                    lists.push(new.into_iter());
                }
            }
            seen.blind |= !seen.base && look.blind;
            let most = match look.manner {
                Manner::Newest { .. } | Manner::Since => REMEMBER,
                _ => REMEMBER_ALL,
            };
            let keys = look.found.iter().map(key).collect();
            remember(&mut seen.known, keys, most);
            seen_names.extend(look.found.iter().flat_map(|f| [name(f), own_name(f)]));
            seen.way = look.way;
            seen.base = true;
            seen.answered_at = now;
            seen.silent_since = None;
            self.sources.insert(look.source, seen);
        }
        let mut names: HashSet<String> = before.into_iter().cloned().collect();
        while !lists.is_empty() {
            lists.retain_mut(|l| {
                let Some(found) = l.next() else { return false };
                // The same source has two of this name: that is for people to see. Of two
                // sources it is one work.
                let twin = !names.insert(own_name(&found));
                if !names.insert(name(&found)) && !twin {
                    return true;
                }
                let why = if twin { "name".into() } else { String::new() };
                self.arriving.push(Arriving { found, why });
                true
            });
        }
        remember(&mut self.names, seen_names, 2 * REMEMBER_ALL);
    }

    /// Puts the works that have to wait on the list, up to the next one to download.
    fn next(&mut self, now: Timestamp, waits: &mut usize) -> Option<Found> {
        while !self.arriving.is_empty() {
            let one = &self.arriving[0];
            let paid = one.found.license.as_ref().and_then(|l| l.commercial) == Some(false);
            if self.commercial && paid {
                self.arriving.remove(0);
                continue;
            }
            let why = match one.why.as_str() {
                "" if self.today(now) >= self.per_day as usize => "count".to_string(),
                "" => return Some(one.found.clone()),
                why => why.to_string(),
            };
            let found = self.arriving.remove(0).found;
            self.wait(found, &why, *waits);
            *waits += 1;
        }
        None
    }

    /// `place`: how many of this look wait already; the newest stands first.
    fn wait(&mut self, found: Found, why: &str, place: usize) {
        let key = key(&found);
        self.waiting.retain(|w| w.key != key);
        let why = why.into();
        let place = place.min(self.waiting.len());
        self.waiting.insert(place, Waiting { key, why, found });
        self.waiting.truncate(MAX_WAITING);
    }

    fn got(&mut self, found: &Found) {
        remember(&mut self.got, vec![key(found), name(found)], REMEMBER_ALL);
    }

    fn today(&self, now: Timestamp) -> usize {
        let day = |t: &&Timestamp| now - **t < DAY && **t <= now;
        self.taken_at.iter().filter(day).count()
    }
}

/// What Download would take, without programs. `None`: there was nothing else.
fn wanted(files: Vec<FoundFile>) -> Option<Vec<FoundFile>> {
    let some = !files.is_empty();
    let program = |s: &str| works::is_program(s);
    let mut files: Vec<_> = files
        .into_iter()
        .filter(|f| !program(&f.name) && !program(&f.url))
        .collect();
    if some && files.is_empty() {
        return None;
    }
    if files.len() > 1 {
        files.retain(|f| f.best);
    }
    Some(files)
}

impl Core {
    pub fn topics(&self) -> Vec<TopicInfo> {
        let sources = self.hub_sources();
        let all = self.0.topics.lock().clone();
        all.into_iter()
            .map(|t| {
                let asked = askable(&sources, &t.kind);
                let states = asked.map(|s| TopicSource {
                    id: s.id.clone(),
                    name: s.name.clone(),
                    state: state(t.sources.get(&s.id)),
                });
                TopicInfo {
                    sources: states.collect(),
                    id: t.id,
                    words: t.words,
                    kind: t.kind,
                    commercial: t.commercial,
                    per_day: t.per_day,
                    max_bytes: t.max_bytes,
                    paused: t.paused,
                    looking: t.looking,
                    checked_at: t.checked_at,
                    taken: t.taken,
                    last_title: t.last_title,
                    waiting: t.waiting,
                }
            })
            .collect()
    }

    pub(crate) fn load_topics(&self) {
        let rows = self.0.db.topics().unwrap_or_default();
        let all = rows.iter().filter_map(|r| serde_json::from_str(r).ok());
        *self.0.topics.lock() = all
            .map(|t: Topic| Topic {
                // ADM was closed before these were decided about.
                next_at: if t.arriving.is_empty() { t.next_at } else { 0 },
                ..t
            })
            .collect();
    }

    fn topic(&self, id: &str) -> Option<Topic> {
        self.0.topics.lock().iter().find(|t| t.id == id).cloned()
    }

    /// Changes a topic and keeps it. `None`: it isn't followed any more.
    fn with_topic<T>(&self, id: &str, f: impl FnOnce(&mut Topic) -> T) -> Option<T> {
        let out = {
            let mut all = self.0.topics.lock();
            let t = all.iter_mut().find(|t| t.id == id)?;
            let out = f(t);
            // Written while the list is locked: a topic removed meanwhile stays removed.
            let row = serde_json::to_string(t).map_err(anyhow::Error::from);
            if let Err(e) = row.and_then(|r| Ok(self.0.db.upsert_topic(id, &r)?)) {
                tracing::warn!("saving a followed topic: {e:#}");
            }
            out
        };
        self.emit(CoreEvent::TopicsChanged(self.topics()));
        Some(out)
    }

    /// Follows a topic; its sources are looked at for the first time in the background.
    pub fn follow_topic(&self, r: TopicRequest) -> Result<TopicInfo> {
        let words = plain_words(&r.words);
        if words.is_empty() || !recipe::KINDS.contains(&r.kind.as_str()) || r.kind == apps::KIND {
            bail!(NOT_A_SOURCE);
        }
        let id = uuid::Uuid::new_v4().simple().to_string();
        {
            let mut all = self.0.topics.lock();
            let same = |t: &Topic| t.kind == r.kind && plain(&t.words) == plain(&words);
            if all.iter().any(same) {
                bail!(THERE);
            }
            if all.len() >= MAX_TOPICS {
                bail!(MANY);
            }
            all.push(Topic {
                id: id.clone(),
                words,
                kind: r.kind,
                commercial: r.commercial,
                per_day: r.per_day.clamp(1, 100),
                max_bytes: r.max_bytes,
                added_at: now_ms(),
                // Not the loop's turn: the look below is its first one.
                next_at: now_ms() + AGAIN,
                ..Default::default()
            });
        }
        self.with_topic(&id, |t| t.looking = true);
        let core = self.clone();
        let first = id.clone();
        let _rt = crate::rt::enter();
        tokio::spawn(async move { core.look_now(&first).await });
        let mut all = self.topics().into_iter();
        all.find(|t| t.id == id).ok_or_else(|| anyhow!(THERE))
    }

    pub fn change_topic(&self, id: &str, c: TopicChange) {
        self.with_topic(id, |t| {
            t.paused = c.paused.unwrap_or(t.paused);
            if !t.paused && !t.arriving.is_empty() {
                t.next_at = 0;
            }
            t.per_day = c.per_day.map_or(t.per_day, |n| n.clamp(1, 100));
            t.max_bytes = c.max_bytes.unwrap_or(t.max_bytes);
        });
    }

    pub fn unfollow_topic(&self, id: &str) -> Result<()> {
        {
            let mut all = self.0.topics.lock();
            all.retain(|t| t.id != id);
            self.0.db.delete_topic(id)?;
        }
        self.emit(CoreEvent::TopicsChanged(self.topics()));
        Ok(())
    }

    /// How a source is asked for this kind, a mark that changes when that does, and whether it
    /// looks for the words in names and makers alone.
    fn manner(&self, source: &str, kind: &str) -> Result<(Manner, String, bool)> {
        if self.coded_addon(source)?.is_some() {
            return Ok((Manner::Paged, "code".into(), false));
        }
        let r = self.source(source)?;
        let of_kind = |s: &&recipe::Search| s.kinds.contains_key(kind) && !s.browser;
        let asked: Vec<_> = r.search.iter().filter(of_kind).collect();
        let paged = |url: &str| {
            ["{page}", "{start}", "{offset}"]
                .iter()
                .any(|g| url.contains(g))
        };
        // Works of other kinds are left out here: an empty page isn't the end there.
        let mixed = |s: &&recipe::Search| s.kinds.len() > 1 && !s.url.contains("{kind}");
        let manner = match &asked[..] {
            [] => bail!(NOT_A_SOURCE),
            [s] if s.newest.contains("{since}") => Manner::Since,
            [s] if !s.newest.is_empty() => Manner::Newest {
                paged: s.html.is_none() && paged(&s.newest),
            },
            all if all.iter().all(|s| s.local) => Manner::Whole,
            all if all.iter().all(|s| match &s.html {
                Some(h) => !h.next.is_empty(),
                None => paged(&s.url),
            }) && !all.iter().any(mixed) =>
            {
                Manner::Paged
            }
            _ => Manner::Single,
        };
        let there =
            |s: &&recipe::Search| ["{all}", "{intitle}"].iter().any(|g| s.newest.contains(g));
        let sure = matches!(manner, Manner::Newest { .. }) && asked.iter().any(there);
        Ok((manner, short(&[&serde_json::to_string(&asked)?]), sure))
    }

    async fn topic_look(&self, t: &Topic, source: &SourceInfo) -> Result<Look> {
        let title = &source.name;
        let source = source.id.as_str();
        let (manner, way, sure) = self.manner(source, &t.kind)?;
        let seen = t.sources.get(source).filter(|s| s.base && s.way == way);
        let pages = match manner {
            Manner::Newest { paged: true } if seen.is_some() => BACK,
            Manner::Paged => WHOLE,
            _ => 1,
        };
        let answered = seen.map_or_else(now_ms, |s| s.answered_at);
        let since = (answered - LATE) / 1000;
        let known: HashSet<&String> = seen.iter().flat_map(|s| &s.known).collect();
        let names: HashSet<&String> = t.names.iter().collect();
        let mut had = HashSet::new();
        let mut found = Vec::new();
        let mut ended = false;
        for page in 1..=pages {
            let l = self.hub_look_at(source, &t.kind, &t.words, page, "", Some(since));
            let l = match l.await {
                Ok(l) => l,
                // How sites say that there is no such page, or nothing new.
                Err(e) if e.to_string() == MISSING && (page > 1 || manner == Manner::Since) => {
                    Vec::new()
                }
                Err(e) => return Err(e),
            };
            let before = found.len();
            found.extend(l.into_iter().filter(|f| had.insert(key(f))));
            ended = found.len() == before;
            // By its name, where the addresses change every time.
            let met = found[before..]
                .iter()
                .any(|f| known.contains(&key(f)) || names.contains(&own_name(f)));
            if ended || (met && manner != Manner::Paged) {
                break;
            }
        }
        if manner == Manner::Whole {
            // An episode of a podcast doesn't repeat the podcast's name.
            found.retain(|f| says(f, title, &t.words));
        }
        // It may have been switched off meanwhile, and then says nothing.
        if !self.hub_sources().iter().any(|s| s.id == source && s.on) {
            bail!(NOT_A_SOURCE);
        }
        let blind = match manner {
            Manner::Newest { .. } | Manner::Since => false,
            Manner::Whole => found.len() > REMEMBER_ALL,
            Manner::Paged => !ended,
            Manner::Single => found.len() >= SHORT,
        };
        Ok(Look {
            source: source.into(),
            way,
            manner,
            found,
            blind,
            sure: sure || manner == Manner::Whole,
        })
    }

    /// Looks at a topic now, unless that is being done.
    pub async fn check_topic(&self, id: &str) -> Result<Came> {
        let busy = self.with_topic(id, |t| std::mem::replace(&mut t.looking, true));
        if busy != Some(false) {
            return Ok(Came::default());
        }
        self.look_now(id).await
    }

    async fn look_now(&self, id: &str) -> Result<Came> {
        // One look at a time: the sources are asked by one topic after the other.
        let _one = self.0.topic_check.lock().await;
        let mut came = Came::default();
        let looked = self.look(id).await;
        // Without a network they would all end up waiting.
        if looked.is_ok() {
            self.bring_all(id, &mut came).await;
        }
        self.with_topic(id, |t| t.looking = false);
        looked.map(|()| came)
    }

    /// Asks the sources and notes what they have.
    async fn look(&self, id: &str) -> Result<()> {
        let sources = self.hub_sources();
        let mut looks = Vec::new();
        let mut silent = Vec::new();
        let mut last = None;
        let Some(t) = self.topic(id) else {
            return Ok(());
        };
        let mut blind = 0;
        for s in askable(&sources, &t.kind) {
            let same = |seen: &&Seen| self.manner(&s.id, &t.kind).is_ok_and(|m| m.1 == seen.way);
            if t.sources.get(&s.id).filter(same).is_some_and(|s| s.blind) {
                blind += 1;
                continue;
            }
            match self.topic_look(&t, s).await {
                Ok(l) => looks.push(l),
                Err(e) if e.to_string() == NOT_A_SOURCE => {}
                Err(e) => {
                    tracing::info!("a topic at {}: {e:#}", s.id);
                    silent.push(s.id.clone());
                    last = Some(e);
                }
            }
        }
        let now = now_ms();
        let nobody = looks.is_empty() && (blind == 0 || last.is_some());
        // One that was switched off is forgotten, also when that happened just now: switched on
        // again, it starts with a first look.
        let sources = self.hub_sources();
        let on: HashSet<&String> = askable(&sources, &t.kind).map(|s| &s.id).collect();
        looks.retain(|l| on.contains(&l.source));
        self.with_topic(id, |t| {
            t.sources.retain(|s, _| on.contains(s));
            for s in silent {
                if on.contains(&s) {
                    let seen = t.sources.entry(s).or_default();
                    seen.silent_since.get_or_insert(now);
                }
            }
            t.next_at = now + if nobody { AGAIN } else { EVERY };
            if !nobody {
                t.checked_at = Some(now);
            }
            t.note(looks, now);
        });
        match last {
            Some(e) if nobody => Err(e),
            _ => Ok(()),
        }
    }

    /// Decides about the works that arrived, one after another. Each is kept until then, so
    /// closing ADM meanwhile loses none.
    async fn bring_all(&self, id: &str, came: &mut Came) {
        let mut waits = 0;
        loop {
            if self.topic(id).is_none_or(|t| t.paused) {
                return;
            }
            let next = self.with_topic(id, |t| t.next(now_ms(), &mut waits));
            came.waiting = waits;
            let Some(found) = next.flatten() else { return };
            let brought = self.bring(id, &found).await;
            if matches!(brought, Brought::Stopped) {
                return;
            }
            self.with_topic(id, |t| {
                // It is still the first one: only one look goes on at a time.
                t.arriving.retain(|a| key(&a.found) != key(&found));
                match brought {
                    Brought::Taken => {
                        let now = now_ms();
                        came.taken += 1;
                        t.got(&found);
                        t.taken += 1;
                        t.taken_at.retain(|t| now - t < DAY);
                        t.taken_at.push(now);
                        t.last_title = Some(found.title);
                    }
                    Brought::Waits(why) => {
                        t.wait(found, why, waits);
                        waits += 1;
                    }
                    Brought::Nothing | Brought::Stopped => {}
                }
            });
            came.waiting = waits;
        }
    }

    /// Whether a file of this work is in the list already, or was thrown away from it.
    fn has_work(&self, found: &Found, files: &[FoundFile]) -> bool {
        let page = Some(&found.page).filter(|p| !p.is_empty() && !found.files.is_empty());
        self.0.state.lock().items.values().any(|i| {
            files.iter().any(|f| f.url == i.url) || (page.is_some() && i.referer.as_ref() == page)
        })
    }

    /// Downloads a new work, unless it has to wait.
    async fn bring(&self, id: &str, found: &Found) -> Brought {
        // Downloaded for another topic, or put away there.
        let own = [key(found), name(found)];
        let elsewhere = |o: &Topic| own.iter().any(|k| o.got.contains(k));
        if self.0.topics.lock().iter().any(elsewhere) {
            return Brought::Nothing;
        }
        let Ok(opened) = self.hub_files(found).await else {
            return Brought::Waits("silent");
        };
        let mut found = found.clone();
        found.license = found.license.or(opened.license);
        let Some(files) = wanted(opened.files) else {
            return Brought::Nothing;
        };
        if files.is_empty() {
            return Brought::Waits("files");
        }
        let mut items = self.hub_items(&found, &files);
        let settings = self.settings();
        for i in items.iter_mut().take(ASK_SIZES) {
            // Without a name the server says what it is.
            let named = i.file_name.as_deref().and_then(pick::ending).is_some();
            if i.size.is_some() && named {
                continue;
            }
            let Ok(p) = crate::manager::jobs::probe(self, i, &settings).await else {
                continue;
            };
            if !named && works::is_program(&p.file_name) {
                return Brought::Nothing;
            }
            // A small file that leads to a large one.
            if !simple(&p.final_url) || !simple(&p.file_name) {
                return Brought::Waits("unknown");
            }
            i.size = i.size.or(p.size);
        }
        // Asking took a while: what holds now counts.
        let Some(t) = self.topic(id).filter(|t| !t.paused) else {
            return Brought::Stopped;
        };
        if (t.commercial && !free(&found)) || self.has_work(&found, &files) {
            return Brought::Nothing;
        }
        let sources = self.hub_sources();
        if !sources.iter().any(|s| s.id == found.source && s.on) {
            return Brought::Nothing;
        }
        let sizes: Option<Vec<u64>> = items.iter().map(|i| i.size).collect();
        match sizes {
            // How large a torrent or a stream is shows only when it runs.
            _ if t.max_bytes > 0 && !items.iter().all(|i| simple(&i.url)) => {
                return Brought::Waits("unknown");
            }
            None if t.max_bytes > 0 => return Brought::Waits("unknown"),
            Some(s) if t.max_bytes > 0 && s.iter().sum::<u64>() > t.max_bytes => {
                return Brought::Waits("size");
            }
            _ => {}
        }
        match self.add_items(items, StartMode::Now) {
            Ok(l) if !l.is_empty() => Brought::Taken,
            Ok(_) => Brought::Nothing,
            Err(e) => {
                tracing::warn!("adding a new work: {e:#}");
                Brought::Waits("silent")
            }
        }
    }

    /// Downloads a work that waits, however large it is.
    pub async fn take_waiting(&self, id: &str, waiting: &str) -> Result<()> {
        let Some(t) = self.topic(id) else {
            return Ok(());
        };
        let Some(mut w) = t.waiting.into_iter().find(|w| w.key == waiting) else {
            return Ok(());
        };
        let opened = self.hub_files(&w.found).await?;
        w.found.license = w.found.license.or(opened.license);
        if t.commercial && !free(&w.found) {
            bail!(NOT_FREE);
        }
        let files = wanted(opened.files).unwrap_or_default();
        if files.is_empty() {
            bail!(NO_FILES);
        }
        // Clicked twice, it is added once.
        let mine = self.with_topic(id, |t| {
            let before = t.waiting.len();
            t.waiting.retain(|x| x.key != w.key);
            t.waiting.len() < before
        });
        if mine != Some(true) {
            return Ok(());
        }
        // It was opened and downloaded from there, perhaps.
        let there = self.has_work(&w.found, &files);
        let added = if there {
            Ok(Vec::new())
        } else {
            self.hub_download(&w.found, &files, StartMode::Now)
        };
        self.with_topic(id, |t| match &added {
            Ok(_) => {
                t.got(&w.found);
                if !there {
                    t.taken += 1;
                    t.last_title = Some(w.found.title);
                }
            }
            Err(_) => t.wait(w.found, &w.why, 0),
        });
        added.map(|_| ())
    }

    /// Takes a work off the waiting list; it doesn't come again.
    pub fn drop_waiting(&self, id: &str, waiting: &str) {
        self.with_topic(id, |t| {
            if let Some(i) = t.waiting.iter().position(|w| w.key == waiting) {
                let w = t.waiting.remove(i);
                t.got(&w.found);
            }
        });
    }

    /// Looks at the topics whose turn it is, all day long.
    pub(crate) async fn topic_loop(self) {
        // Let the app start first.
        tokio::time::sleep(Duration::from_secs(40)).await;
        loop {
            let now = now_ms();
            // A clock set back leaves a time far in the future: that counts as due, too.
            let due = |t: &&Topic| !t.paused && (now >= t.next_at || t.next_at > now + EVERY);
            let due = self.0.topics.lock().iter().find(due).map(|t| t.id.clone());
            if let Some(id) = due
                && let Err(e) = self.check_topic(&id).await
                && e.to_string() != BUSY
            {
                tracing::warn!("looking at a topic: {e:#}");
            }
            tokio::time::sleep(Duration::from_secs(15)).await;
        }
    }
}

/// Whether its licence allows commercial use; one that isn't known doesn't.
fn free(f: &Found) -> bool {
    let commercial = |l: &License| l.commercial == Some(true);
    f.license.as_ref().is_some_and(commercial)
}

/// Whether an address or a name is a file's own, not that of a torrent or a stream.
fn simple(s: &str) -> bool {
    ItemKind::from_url(s) == ItemKind::Http
}

/// The sources a topic of this kind is looked for on.
fn askable<'a>(all: &'a [SourceInfo], kind: &'a str) -> impl Iterator<Item = &'a SourceInfo> {
    all.iter()
        .filter(move |s| s.on && s.browser.is_empty() && s.kinds.contains(&kind))
}

fn state(seen: Option<&Seen>) -> &'static str {
    match seen {
        None => "new",
        Some(s) => match s.silent_since {
            // The first look failed, or it hasn't answered for a day.
            Some(t) if !s.base || now_ms() - t >= DAY => "silent",
            _ if s.blind => "blind",
            _ => "on",
        },
    }
}

#[cfg(test)]
#[path = "topics_tests.rs"]
mod tests;
