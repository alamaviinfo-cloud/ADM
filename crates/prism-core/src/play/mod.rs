//! Watching a film while it is still being downloaded. The film window is a program of its own
//! (`adm-player`); here is what it reads: the file over a local address that waits for bytes which
//! aren't there yet ([`serve`]), and the engine asks for those first.

mod engine;
mod serve;

pub use engine::{InstallStep, PlayerInfo};

use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use anyhow::{Context, Result, anyhow, bail};
use parking_lot::Mutex;
use prism_engine::{DownloadHandle, ResumeState};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::manager::{Core, Job};
use crate::model::{DownloadItem, ItemKind, Status};

/// Nothing of the film is there yet, not even its file.
pub const TOO_EARLY: &str = "play-early";
/// The film's parts come one by one (sites like YouTube, streams, torrents): not yet watchable.
pub const NOT_YET: &str = "play-kind";
pub const GONE: &str = "play-gone";

/// The database's name for the places films were left at.
const PLACES: &str = "playPlaces";
const MAX_PLACES: usize = 200;
/// A server without ranges gets there by itself: a request so little ahead is waited for.
const SOON_THERE: u64 = 2 * 1024 * 1024;
/// From here on a film counts as seen to its end.
const SEEN: f64 = 0.95;

/// What the film window is given.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Film {
    pub session: String,
    pub url: String,
    pub title: String,
    pub size: Option<u64>,
    /// Whether any place can be asked for, also one that isn't there yet.
    pub seekable: bool,
    /// Where it was left, in milliseconds.
    pub at_ms: u64,
    /// Subtitles that lie beside the film.
    pub subtitles: Vec<PathBuf>,
}

/// How the download of a film stands.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayState {
    /// What is there, as bytes.
    pub ranges: Vec<Range<u64>>,
    pub size: Option<u64>,
    pub speed: u64,
    pub status: PlayStatus,
    pub error: Option<String>,
    /// The film waits for bytes.
    pub waiting: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PlayStatus {
    #[default]
    Downloading,
    Paused,
    Failed,
    Done,
    /// The file or its entry was deleted.
    Gone,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Place {
    id: String,
    at_ms: u64,
}

/// One film that is open.
pub(crate) struct Session {
    pub item: String,
    /// Stays open: the file may get its final name meanwhile.
    file: File,
    pub closed: CancellationToken,
    /// The requests being answered. Only the newest says which place is watched.
    turns: Mutex<BTreeSet<u64>>,
    pub waiting: AtomicU64,
    /// The file is all there. It can be watched to its end even when it leaves ADM's list.
    whole: AtomicBool,
}

#[derive(Default)]
pub(crate) struct Play {
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    port: tokio::sync::Mutex<Option<u16>>,
    /// Held while the engine is installed or removed.
    installing: tokio::sync::Mutex<()>,
}

/// How reading goes on at a place.
pub(crate) enum There {
    /// So many bytes can be read.
    Bytes(u64),
    /// They come; this download brings them.
    Coming(DownloadHandle),
    /// They don't come now: paused, failed, or between two starts.
    Resting,
    /// The film ends here.
    End,
    Gone,
}

/// What is known about a film's download right now.
struct Now {
    item: DownloadItem,
    handle: Option<DownloadHandle>,
    resume: Option<ResumeState>,
}

impl Now {
    /// Every byte is in the file itself: finished, or being scanned or converted.
    fn whole(&self) -> bool {
        let i = &self.item;
        let looked_at = i.status == Status::Processing
            && self.handle.is_none()
            && i.resume.is_none()
            && i.size == Some(i.downloaded);
        i.status == Status::Completed || looked_at
    }

    fn ranges(&self) -> Vec<Range<u64>> {
        if self.whole() {
            let whole = 0..self.item.size.unwrap_or(self.item.downloaded);
            return Vec::from([whole]);
        }
        // One that is still connecting doesn't know yet what an earlier run brought.
        let knows = |h: &&DownloadHandle| h.written_changed().is_some();
        if let Some(h) = self.handle.as_ref().filter(knows) {
            return h.written_ranges();
        }
        let mut all: Vec<Range<u64>> = Vec::new();
        let saved = self.resume.iter().flat_map(|r| r.segments.clone());
        let mut segs: Vec<_> = saved.filter(|s| s.pos > s.start).collect();
        segs.sort_by_key(|s| s.start);
        for s in segs {
            match all.last_mut() {
                Some(last) if last.end == s.start => last.end = s.pos,
                _ => all.push(s.start..s.pos),
            }
        }
        all
    }

    fn part_path(&self) -> Option<PathBuf> {
        self.handle
            .as_ref()
            .and_then(DownloadHandle::part_path)
            .or_else(|| Some(self.resume.as_ref()?.part_path.clone()))
    }

    fn seekable(&self) -> bool {
        self.whole() || self.item.size.is_some() && self.item.resumable != Some(false)
    }
}

impl Core {
    fn play_now(&self, id: &str) -> Option<Now> {
        let st = self.0.state.lock();
        let item = st.items.get(id).filter(|i| !i.trashed)?.clone();
        let handle = match st.jobs.get(id) {
            Some(Job::Engine(j)) => Some(j.handle().clone()),
            _ => None,
        };
        let resume = item.resume.clone();
        let resume = resume.and_then(|r| serde_json::from_value(r).ok());
        Some(Now {
            item,
            handle,
            resume,
        })
    }

    /// Opens a film, whole or still coming, for the film window.
    pub async fn play_open(&self, id: &str) -> Result<Film> {
        let now = self.play_now(id).ok_or_else(|| anyhow!(GONE))?;
        let item = &now.item;
        let whole = now.whole();
        if !whole && !matches!(item.kind, ItemKind::Http | ItemKind::Ftp) {
            bail!(NOT_YET);
        }
        let path = if whole {
            item.path()
        } else {
            now.part_path().ok_or_else(|| anyhow!(TOO_EARLY))?
        };
        let file = match File::open(&path) {
            Ok(f) if f.metadata()?.is_file() => f,
            Ok(_) => bail!(NOT_YET),
            Err(_) if whole => bail!(GONE),
            Err(_) => bail!(TOO_EARLY),
        };
        let session = Arc::new(Session {
            item: id.into(),
            file,
            closed: CancellationToken::new(),
            turns: Default::default(),
            waiting: AtomicU64::new(0),
            whole: AtomicBool::new(whole),
        });
        let key = crate::ipc::random_token();
        let port = self.play_port().await?;
        let name = percent_encoding::utf8_percent_encode(
            &item.file_name,
            percent_encoding::NON_ALPHANUMERIC,
        );
        let film = Film {
            url: format!("http://127.0.0.1:{port}/{key}/{name}"),
            title: self.play_title(item),
            size: item.size,
            seekable: now.seekable(),
            at_ms: self
                .play_places()
                .iter()
                .find(|p| p.id == id)
                .map_or(0, |p| p.at_ms),
            subtitles: beside(&item.path()),
            session: key.clone(),
        };
        self.0.play.sessions.lock().insert(key, session);
        Ok(film)
    }

    fn play_title(&self, item: &DownloadItem) -> String {
        let named = item.media.as_ref().and_then(|m| m.title.clone());
        let named = named.filter(|t| !t.trim().is_empty());
        named.unwrap_or_else(|| {
            let name = item.file_name.as_str();
            name.rsplit_once('.').map_or(name, |(stem, _)| stem).into()
        })
    }

    fn play_any_open(&self) -> bool {
        !self.0.play.sessions.lock().is_empty()
    }

    fn play_session(&self, key: &str) -> Option<Arc<Session>> {
        self.0.play.sessions.lock().get(key).cloned()
    }

    /// The film window is closed: its address is no longer good for anything.
    pub fn play_close(&self, key: &str) {
        let Some(s) = self.0.play.sessions.lock().remove(key) else {
            return;
        };
        s.closed.cancel();
        if let Some(h) = self.play_now(&s.item).and_then(|n| n.handle) {
            h.watch(None, false);
        }
    }

    pub fn play_state(&self, key: &str) -> Option<PlayState> {
        let s = self.play_session(key)?;
        if s.deleted() {
            return Some(PlayState {
                status: PlayStatus::Gone,
                ..Default::default()
            });
        }
        let now = self.play_now(&s.item);
        if let Some(size) = s.whole_size(now.as_ref()) {
            let whole = 0..size;
            return Some(PlayState {
                ranges: Vec::from([whole]),
                size: Some(size),
                status: PlayStatus::Done,
                ..Default::default()
            });
        }
        let Some(now) = now else {
            return Some(PlayState {
                status: PlayStatus::Gone,
                ..Default::default()
            });
        };
        let status = match now.item.status {
            Status::Failed => PlayStatus::Failed,
            s if s.is_active() || now.handle.is_some() => PlayStatus::Downloading,
            _ => PlayStatus::Paused,
        };
        Some(PlayState {
            ranges: now.ranges(),
            size: now.item.size,
            speed: now.handle.as_ref().map_or(0, |h| h.snapshot().speed),
            status,
            error: now.item.error.clone(),
            waiting: s.waiting.load(Ordering::Relaxed) > 0,
        })
    }

    /// Remembers where a film was left. One seen to its end starts anew the next time.
    pub fn play_place(&self, key: &str, at_ms: u64, length_ms: u64) -> Result<()> {
        let s = self.play_session(key).context(GONE)?;
        let mut all = self.play_places();
        all.retain(|p| p.id != s.item);
        if length_ms > 0 && (at_ms as f64) < length_ms as f64 * SEEN && at_ms > 0 {
            all.push(Place {
                id: s.item.clone(),
                at_ms,
            });
        }
        let old = all.len().saturating_sub(MAX_PLACES);
        all.drain(..old);
        Ok(self
            .0
            .db
            .set_setting(PLACES, &serde_json::to_string(&all)?)?)
    }

    fn play_places(&self) -> Vec<Place> {
        let kept = self.0.db.get_setting(PLACES).ok().flatten();
        kept.and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    /// Whether the bytes of a film at `at` can be read.
    pub(crate) fn play_there(&self, s: &Session, at: u64) -> There {
        if s.deleted() {
            return There::Gone;
        }
        let now = self.play_now(&s.item);
        if let Some(size) = s.whole_size(now.as_ref()) {
            return match size.saturating_sub(at) {
                0 => There::End,
                n => There::Bytes(n),
            };
        }
        let Some(now) = now else {
            return There::Gone;
        };
        if now.item.size.is_some_and(|size| at >= size) {
            return There::End;
        }
        if let Some(r) = now.ranges().into_iter().find(|r| r.contains(&at)) {
            return There::Bytes(r.end - at);
        }
        match now.handle {
            Some(h) if !h.is_finished() => There::Coming(h),
            _ => There::Resting,
        }
    }

    /// Tells the download where the reader is.
    fn play_tell(&self, s: &Session, at: u64) {
        if let Some(h) = self.play_now(&s.item).and_then(|n| n.handle) {
            h.watch(Some(at), false);
        }
    }

    /// Whether a request for this place would never be answered.
    pub(crate) fn play_out_of_reach(&self, s: &Session, at: u64) -> bool {
        let there = |now: &Now| now.ranges().first().map_or(0, |r| r.end);
        self.play_now(&s.item)
            .is_some_and(|now| !now.seekable() && there(&now) + SOON_THERE < at)
    }

    pub(crate) fn play_size(&self, s: &Session) -> Option<u64> {
        let now = self.play_now(&s.item);
        s.whole_size(now.as_ref()).or_else(|| now?.item.size)
    }
}

impl Session {
    /// The size of a file that is all there; one that was stays so, whatever becomes of its entry.
    fn whole_size(&self, now: Option<&Now>) -> Option<u64> {
        if now.is_some_and(Now::whole) {
            self.whole.store(true, Ordering::Relaxed);
        }
        let whole = self.whole.load(Ordering::Relaxed);
        whole.then(|| self.file.metadata().map_or(0, |m| m.len()))
    }

    /// Whether the file was deleted; it can still be read here, but nobody would know why.
    fn deleted(&self) -> bool {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            self.file.metadata().is_ok_and(|m| m.nlink() == 0)
        }
        #[cfg(not(unix))]
        false
    }

    pub(crate) fn read(&self, at: u64, most: usize) -> std::io::Result<Vec<u8>> {
        let mut buf = vec![0; most];
        #[cfg(unix)]
        let n = std::os::unix::fs::FileExt::read_at(&self.file, &mut buf, at)?;
        #[cfg(windows)]
        let n = std::os::windows::fs::FileExt::seek_read(&self.file, &mut buf, at)?;
        buf.truncate(n);
        Ok(buf)
    }
}

/// Subtitles with the film's name: "Film.srt", "Film.tr.srt".
fn beside(film: &std::path::Path) -> Vec<PathBuf> {
    const SORTS: [&str; 5] = ["srt", "vtt", "ass", "ssa", "sub"];
    let (Some(dir), Some(stem)) = (film.parent(), film.file_stem().and_then(|s| s.to_str())) else {
        return Vec::new();
    };
    let ours = |p: &PathBuf| {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        name.strip_prefix(stem).is_some_and(|rest| {
            rest.starts_with('.')
                && rest
                    .rsplit('.')
                    .next()
                    .is_some_and(|e| SORTS.contains(&e.to_ascii_lowercase().as_str()))
        })
    };
    let all = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut all: Vec<PathBuf> = all.map(|e| e.path()).filter(ours).take(20).collect();
    all.sort();
    all
}
