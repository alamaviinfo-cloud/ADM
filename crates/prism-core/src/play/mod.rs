//! Watching a film while it is still being downloaded. The film window is a program of its own
//! (`adm-player`); here is what it reads: the film's files ([`files`]) or its segments
//! ([`stream`]) over a local address that waits for what isn't there yet ([`serve`]), and the
//! engine asks for that first.

mod engine;
mod files;
mod length;
mod serve;
mod stream;

pub use engine::{InstallStep, PlayerInfo};

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result, anyhow, bail};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::manager::{Comes, Core, Job, video_temp_dir};
use crate::model::{DownloadItem, ItemKind, Status};
use files::{Part, Which};
use stream::Stream;

/// Nothing of the film is there yet, not even its file.
pub const TOO_EARLY: &str = "play-early";
/// The film comes in a way that shows nothing before the end.
pub const NOT_YET: &str = "play-kind";
pub const GONE: &str = "play-gone";
/// A torrent has several films, and nobody said which.
pub const WHICH: &str = "play-which";

/// The database's name for the places films were left at.
const PLACES: &str = "playPlaces";
const MAX_PLACES: usize = 200;
/// A server without ranges gets there by itself: a request so little ahead is waited for.
const SOON_THERE: u64 = 2 * 1024 * 1024;
/// From here on a film counts as seen to its end.
const SEEN: f64 = 0.95;
/// Where an item's request keeps [`Films`]; the windows look there too.
const NOTE: &str = "watch";

/// What can be watched of a download whose film isn't simply its file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Films {
    /// The picture and the sound (or one file with both), by their names in the work folder.
    Apart(Vec<String>),
    /// A stream whose segments can be followed.
    Stream,
    /// The films among a torrent's files.
    Files(Vec<TorrentFilm>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TorrentFilm {
    index: usize,
    /// Its path in the torrent.
    name: String,
    size: u64,
}

/// The names a menu can hold.
const MAX_FILMS: usize = 200;

impl Films {
    fn of(item: &DownloadItem) -> Option<Self> {
        serde_json::from_value(item.request.as_ref()?.get(NOTE)?.clone()).ok()
    }
}

/// The films among a torrent's files, in the order of their names.
pub(crate) fn films_in(meta: &prism_torrent::TorrentMeta) -> Option<Films> {
    let builtin = crate::categories::builtin_categories();
    let film =
        |f: &&prism_torrent::TorrentFile| crate::categories::classify(&builtin, &f.path) == "video";
    let mut all: Vec<TorrentFilm> = meta
        .files
        .iter()
        .filter(film)
        .map(|f| TorrentFilm {
            index: f.index,
            name: f.path.clone(),
            size: f.size,
        })
        .collect();
    all.sort_by(|a, b| a.name.cmp(&b.name));
    all.truncate(MAX_FILMS);
    (!all.is_empty()).then_some(Films::Files(all))
}

/// Keeps in the item what can be watched of it. Told again and again, it writes only news.
pub(crate) fn note(core: &Core, id: &str, films: Option<Films>) {
    if core.item(id).is_none_or(|i| Films::of(&i) == films) {
        return;
    }
    core.with_item(id, |i| {
        let request = i.request.get_or_insert_with(|| json!({}));
        let Some(all) = request.as_object_mut() else {
            return;
        };
        match films.as_ref().map(serde_json::to_value) {
            Some(Ok(films)) => _ = all.insert(NOTE.into(), films),
            _ => _ = all.remove(NOTE),
        }
    });
}

/// What the film window is given.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Film {
    pub session: String,
    pub url: String,
    /// The sound, when it is in a file of its own.
    pub sound: Option<String>,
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
    /// What can be watched, as parts of `size`: bytes, or milliseconds of a stream. `speed` is
    /// how many of those come in a second.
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
    /// Under what the place it was left at is kept.
    place: String,
    pub closed: CancellationToken,
    /// Requests that wait for bytes.
    pub waiting: AtomicU64,
    pub reads: Reads,
}

/// What a film is read from.
pub(crate) enum Reads {
    /// Its file, or its picture and its sound.
    Files(Vec<Part>),
    Stream(Stream),
}

impl Reads {
    fn parts(&self) -> &[Part] {
        match self {
            Reads::Files(all) => all,
            Reads::Stream(_) => &[],
        }
    }
}

#[derive(Default)]
pub(crate) struct Play {
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    port: tokio::sync::Mutex<Option<u16>>,
    /// Held while the engine is installed or removed.
    installing: tokio::sync::Mutex<()>,
}

impl Core {
    /// The film of a torrent that is meant: `file`, or the only one that is downloaded.
    fn play_which(
        &self,
        item: &DownloadItem,
        films: Vec<TorrentFilm>,
        file: Option<usize>,
    ) -> Result<(TorrentFilm, usize)> {
        let picked = crate::manager::torrent_picked(item);
        let wanted = |f: &TorrentFilm| picked.as_ref().is_none_or(|p| p.contains(&f.index));
        let mut films: Vec<_> = films.into_iter().filter(wanted).collect();
        let count = films.len();
        let film = match file {
            Some(file) => films.into_iter().find(|f| f.index == file),
            None if count > 1 => bail!(WHICH),
            None => films.pop(),
        };
        Ok((film.ok_or_else(|| anyhow!(NOT_YET))?, count))
    }

    /// Opens a film, whole or still coming, for the film window. `file`: which one of a
    /// torrent's, by its index.
    pub async fn play_open(&self, id: &str, file: Option<usize>) -> Result<Film> {
        let item = self.item(id).filter(|i| !i.trashed);
        let item = item.ok_or_else(|| anyhow!(GONE))?;
        let mut path = item.path();
        let mut subtitles = beside(&path);
        let mut title = self.play_title(&item);
        let mut place = id.to_string();
        let stream = matches!(item.kind, ItemKind::Hls | ItemKind::Dash);
        let which = match (item.kind, Films::of(&item)) {
            (ItemKind::Torrent, Some(Films::Files(films))) => {
                let (film, count) = self.play_which(&item, films, file)?;
                let hash = crate::manager::torrent_hash(&item).ok_or_else(|| anyhow!(TOO_EARLY))?;
                path = crate::manager::torrent_file(&item, film.index)
                    .ok_or_else(|| anyhow!(TOO_EARLY))?;
                subtitles = beside(&path);
                if count > 1 {
                    title = stem(&path);
                    place = format!("{id}/{}", film.index);
                }
                vec![Which::Torrent {
                    hash,
                    file: film.index,
                    path: path.clone(),
                    size: film.size,
                }]
            }
            _ if item.status == Status::Completed => vec![Which::Own],
            (ItemKind::Http | ItemKind::Ftp, _) => vec![Which::Own],
            _ if files::is_whole(&item, self.play_runs(id)) => vec![Which::Own],
            _ if stream => vec![],
            (_, Some(Films::Apart(files))) => {
                subtitles.extend(subtitles_in(&video_temp_dir(&item), |_| true));
                files.into_iter().map(Which::Apart).collect()
            }
            (_, None) if self.play_unsure(&item) => bail!(TOO_EARLY),
            _ => bail!(NOT_YET),
        };
        let parts: Vec<Part> = which
            .into_iter()
            .map(|w| self.play_part(id, w))
            .collect::<Result<_>>()?;
        for p in &parts {
            self.play_read_along(p).await?;
        }
        let sizes = parts.iter().map(|p| self.play_size(id, p));
        let size = sizes.sum::<Option<u64>>();
        let seekable = parts.iter().all(|p| self.play_seekable(id, p));
        let key = crate::ipc::random_token();
        let port = self.play_port().await?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let name = percent_encoding::utf8_percent_encode(&name, percent_encoding::NON_ALPHANUMERIC);
        let base = format!("http://127.0.0.1:{port}/{key}");
        let address = |n: usize| format!("{base}/{n}/{name}");
        let (streamed, reads) = match parts.is_empty() {
            true => (true, Reads::Stream(self.play_stream(&item)?)),
            false => (false, Reads::Files(parts)),
        };
        let parts = reads.parts();
        let film = Film {
            url: match streamed {
                true => format!("{base}/film.m3u8"),
                false => address(0),
            },
            sound: (parts.len() > 1).then(|| address(1)),
            title,
            size: size.filter(|_| !streamed),
            seekable,
            at_ms: self
                .play_places()
                .iter()
                .find(|p| p.id == place)
                .map_or(0, |p| p.at_ms),
            subtitles,
            session: key.clone(),
        };
        let session = Arc::new(Session {
            item: id.into(),
            place,
            closed: CancellationToken::new(),
            waiting: AtomicU64::new(0),
            reads,
        });
        self.0.play.sessions.lock().insert(key, session);
        Ok(film)
    }

    fn play_runs(&self, id: &str) -> bool {
        self.play_run(id).is_some()
    }

    /// Which run of the download this is.
    fn play_run(&self, id: &str) -> Option<u64> {
        self.0.state.lock().jobs.get(id).map(Job::serial)
    }

    /// Whether a video is still being looked up: how it will come isn't known.
    fn play_unsure(&self, item: &DownloadItem) -> bool {
        match self.0.state.lock().jobs.get(&item.id) {
            Some(Job::Video(j)) => matches!(j.comes(), Comes::Unknown),
            _ => item.downloaded == 0,
        }
    }

    fn play_title(&self, item: &DownloadItem) -> String {
        let named = item.media.as_ref().and_then(|m| m.title.clone());
        let named = named.filter(|t| !t.trim().is_empty());
        named.unwrap_or_else(|| stem(std::path::Path::new(&item.file_name)))
    }

    fn play_any_open(&self) -> bool {
        !self.0.play.sessions.lock().is_empty()
    }

    fn play_session(&self, key: &str) -> Option<Arc<Session>> {
        self.0.play.sessions.lock().get(key).cloned()
    }

    /// The film window is closed: its address is no longer good for anything.
    pub fn play_close(&self, key: &str) {
        let s = self.0.play.sessions.lock().remove(key);
        if let Some(s) = s {
            self.play_leave(&s);
        }
    }

    /// The window goes on to another film, or to another place of this one: whatever still waits
    /// here ends now, and nothing more is answered. Where it was left can still be told.
    pub fn play_cut(&self, key: &str) {
        if let Some(s) = self.play_session(key) {
            self.play_leave(&s);
        }
    }

    fn play_leave(&self, s: &Session) {
        s.closed.cancel();
        s.reads.parts().iter().for_each(Part::let_go);
        let others = |o: &Arc<Session>| o.item == s.item && !o.closed.is_cancelled();
        if self.0.play.sessions.lock().values().any(others) {
            return;
        }
        match &s.reads {
            Reads::Files(parts) => {
                for p in parts {
                    self.play_tell(&s.item, p, None);
                }
            }
            Reads::Stream(stream) => self.play_leave_stream(&s.item, stream),
        }
    }

    pub fn play_state(&self, key: &str) -> Option<PlayState> {
        let s = self.play_session(key)?;
        let gone = PlayState {
            status: PlayStatus::Gone,
            ..Default::default()
        };
        let has = match &s.reads {
            Reads::Files(parts) => {
                let has = parts.iter().map(|p| self.play_ranges(&s.item, p));
                has.collect::<Option<Vec<_>>>().map(files::together)
            }
            Reads::Stream(stream) => self.play_stream_has(&s.item, stream),
        };
        let Some(has) = has else {
            return Some(gone);
        };
        if has.whole {
            return Some(PlayState {
                ranges: has.ranges,
                size: has.size,
                status: PlayStatus::Done,
                ..Default::default()
            });
        }
        let Some(item) = self.item(&s.item) else {
            return Some(gone);
        };
        let running = self.0.state.lock().jobs.get(&s.item).cloned();
        let status = match item.status {
            Status::Failed => PlayStatus::Failed,
            s if s.is_active() || running.is_some() => PlayStatus::Downloading,
            _ => PlayStatus::Paused,
        };
        let now = running.map(|j| j.progress(&item));
        let speed = now.as_ref().map_or(0, |n| n.speed);
        let speed = match &s.reads {
            Reads::Files(_) => speed,
            // A stream is told in milliseconds; so many of them come in a second.
            Reads::Stream(_) => {
                let bytes = now.and_then(|n| n.size).filter(|b| *b > 0);
                bytes.map_or(0, |b| speed.saturating_mul(has.size.unwrap_or(0)) / b)
            }
        };
        Some(PlayState {
            ranges: has.ranges,
            size: has.size,
            speed,
            status,
            error: item.error,
            waiting: s.waiting.load(Ordering::Relaxed) > 0,
        })
    }

    /// Remembers where a film was left. One seen to its end starts anew the next time.
    pub fn play_place(&self, key: &str, at_ms: u64, length_ms: u64) -> Result<()> {
        let s = self.play_session(key).context(GONE)?;
        let mut all = self.play_places();
        all.retain(|p| p.id != s.place);
        if length_ms > 0 && (at_ms as f64) < length_ms as f64 * SEEN && at_ms > 0 {
            all.push(Place {
                id: s.place.clone(),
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
}

/// A film's name without its folder and its ending.
fn stem(path: &std::path::Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let stem = name.rsplit_once('.').map(|(stem, _)| stem.to_string());
    stem.unwrap_or_else(|| name.into_owned())
}

/// Subtitles with the film's name: "Film.srt", "Film.tr.srt".
fn beside(film: &std::path::Path) -> Vec<PathBuf> {
    let (Some(dir), Some(stem)) = (film.parent(), film.file_stem().and_then(|s| s.to_str())) else {
        return Vec::new();
    };
    subtitles_in(dir, |name| {
        name.strip_prefix(stem).is_some_and(|r| r.starts_with('.'))
    })
}

fn subtitles_in(dir: &std::path::Path, ours: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    const SORTS: [&str; 5] = ["srt", "vtt", "ass", "ssa", "sub"];
    let ours = |p: &PathBuf| {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let sort = name.rsplit('.').next().unwrap_or_default();
        SORTS.contains(&sort.to_ascii_lowercase().as_str()) && ours(name)
    };
    let all = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut all: Vec<PathBuf> = all.map(|e| e.path()).filter(ours).take(20).collect();
    all.sort();
    all
}
