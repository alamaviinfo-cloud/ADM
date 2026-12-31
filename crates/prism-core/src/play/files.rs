//! The files a film is read from while it comes: its own, its picture and its sound in two, or
//! one of a torrent's.

use std::collections::BTreeSet;
use std::fs::File;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use parking_lot::Mutex;
use prism_engine::{DownloadHandle, DownloadState, ResumeState};
use prism_torrent::Reader;

use super::length::Length;
use super::{GONE, NOT_YET, TOO_EARLY};
use crate::manager::{Comes, Core, Job, video_temp_dir};
use crate::model::{DownloadItem, Status};

/// A torrent that checks what is there already gets this long.
const STARTS: Duration = Duration::from_secs(4);

/// Which file of a download it is.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Which {
    /// The download's own.
    Own,
    /// One in a video's work folder, by the name it gets once it is finished.
    Apart(String),
    /// One of a torrent's.
    Torrent {
        hash: String,
        file: usize,
        path: PathBuf,
        size: u64,
    },
}

/// One of the files a film is read from.
pub(crate) struct Part {
    pub which: Which,
    /// Stays open: the file may get its final name meanwhile, or be put together with another.
    file: File,
    /// The requests being answered. Only the newest says which place is watched.
    pub turns: Mutex<BTreeSet<u64>>,
    /// It is all there. It can be watched to its end even when it leaves ADM's list.
    whole: AtomicBool,
    /// Holds the place in a torrent that still comes.
    reader: Mutex<Option<Arc<Reader>>>,
    /// What its header leaves out, once that was looked at.
    pub length: OnceLock<Option<Length>>,
}

/// What brings a file.
#[derive(Clone)]
pub(crate) enum Brings {
    Engine(DownloadHandle),
    Torrent(Arc<Reader>),
}

impl Brings {
    /// Somebody reads at this place; `hungry`: they have been waiting for it.
    pub fn watch(&self, at: u64, hungry: bool) {
        match self {
            Brings::Engine(h) => h.watch(Some(at), hungry),
            Brings::Torrent(r) => r.at(at),
        }
    }

    /// The reader waits for this byte, or for one of the film's other file. Whether connections
    /// elsewhere hold back for it.
    pub fn waits(&self, at: Option<u64>) -> bool {
        match self {
            Brings::Engine(h) => h.reader_waits(at),
            Brings::Torrent(_) => false,
        }
    }

    /// Changes whenever something was written, where that is known.
    pub fn changed(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        match self {
            Brings::Engine(h) => h.written_changed(),
            Brings::Torrent(_) => None,
        }
    }
}

/// How reading goes on at a place.
pub(crate) enum There {
    /// So many bytes can be read.
    Bytes(u64),
    /// They come.
    Coming(Brings),
    /// They don't come now: paused, failed, or between two starts.
    Resting,
    /// The file ends here.
    End,
    Gone,
}

/// What is known about a file's download right now.
pub(super) struct Now {
    pub item: DownloadItem,
    pub handle: Option<DownloadHandle>,
    resume: Option<ResumeState>,
    /// Every byte is in the file.
    whole: bool,
    /// The video is fetched in another way now: this file won't grow any more.
    left: bool,
    /// What a torrent's file has, while the torrent is known.
    pieces: Vec<Range<u64>>,
}

/// Every byte is in the download's own file: finished, or being scanned or converted.
pub(super) fn is_whole(i: &DownloadItem, running: bool) -> bool {
    let looked_at = i.status == Status::Processing
        && !running
        && i.resume.is_none()
        && i.size == Some(i.downloaded);
    i.status == Status::Completed || looked_at
}

impl Now {
    /// The file's size, while it isn't whole.
    fn size(&self, which: &Which) -> Option<u64> {
        match which {
            Which::Own => self.item.size,
            Which::Apart(_) => self
                .handle
                .as_ref()
                .and_then(|h| h.snapshot().total)
                .or_else(|| self.resume.as_ref()?.total_size),
            Which::Torrent { size, .. } => Some(*size),
        }
    }

    fn ranges(&self) -> Vec<Range<u64>> {
        // One that is still connecting doesn't know yet what an earlier run brought.
        let knows = |h: &&DownloadHandle| h.written_changed().is_some();
        if let Some(h) = self.handle.as_ref().filter(knows) {
            return h.written_ranges();
        }
        if !self.pieces.is_empty() {
            return self.pieces.clone();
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

    /// Whether any place can be asked for, also one that isn't there yet.
    fn seekable(&self, which: &Which) -> bool {
        let ranged = match which {
            Which::Own => self.item.resumable != Some(false),
            Which::Apart(_) => match (&self.handle, &self.resume) {
                (Some(h), _) => h.snapshot().resumable,
                (None, resume) => resume.as_ref().is_some_and(|r| r.resumable),
            },
            Which::Torrent { .. } => true,
        };
        self.whole || self.size(which).is_some() && ranged
    }
}

impl Core {
    /// `None`: the download isn't there any more.
    pub(super) fn play_now(&self, id: &str, which: &Which) -> Option<Now> {
        let st = self.0.state.lock();
        let item = st.items.get(id).filter(|i| !i.trashed)?.clone();
        let job = st.jobs.get(id).cloned();
        drop(st);
        let resume = |r: Option<serde_json::Value>| r.and_then(|r| serde_json::from_value(r).ok());
        Some(match which {
            Which::Own => {
                let handle = match job {
                    Some(Job::Engine(j)) => Some(j.handle().clone()),
                    _ => None,
                };
                Now {
                    whole: is_whole(&item, handle.is_some()),
                    resume: resume(item.resume.clone()),
                    left: false,
                    pieces: Vec::new(),
                    handle,
                    item,
                }
            }
            Which::Torrent { hash, file, .. } => {
                let whole = is_whole(&item, job.is_some());
                let engine = self.0.torrent.get().filter(|_| !whole);
                Now {
                    pieces: engine
                        .and_then(|e| e.file_ranges(hash, *file))
                        .unwrap_or_default(),
                    handle: None,
                    resume: None,
                    left: false,
                    whole,
                    item,
                }
            }
            Which::Apart(file) => {
                let kept = item.resume.as_ref().and_then(|r| r.get("streams"));
                let kept = resume(kept.and_then(|s| s.get(file)).cloned());
                let how = match job {
                    Some(Job::Video(j)) => Some(j.comes()),
                    _ => None,
                };
                let (handle, whole, left) = match how {
                    // It rests: a finished stream has its final name.
                    None => {
                        let done = is_whole(&item, false);
                        let there = || video_temp_dir(&item).join(file).is_file();
                        (None, done || there(), false)
                    }
                    Some(Comes::Unknown) => (None, false, false),
                    Some(Comes::Apart(all)) => match all.into_iter().find(|a| a.file == *file) {
                        Some(a) => {
                            let done = |h: &DownloadHandle| h.state() == DownloadState::Completed;
                            let whole = a.handle.as_ref().is_none_or(done);
                            (a.handle, whole, false)
                        }
                        None => (None, false, true),
                    },
                    Some(Comes::Otherwise) => (None, false, true),
                };
                Now {
                    item,
                    handle,
                    resume: kept,
                    whole,
                    left,
                    pieces: Vec::new(),
                }
            }
        })
    }

    pub(super) fn play_part(&self, id: &str, which: Which) -> Result<Part> {
        let now = self.play_now(id, &which).ok_or_else(|| anyhow!(GONE))?;
        if now.left {
            bail!(NOT_YET);
        }
        let own = match &which {
            Which::Own => now.item.path(),
            Which::Apart(file) => video_temp_dir(&now.item).join(file),
            Which::Torrent { path, .. } => path.clone(),
        };
        // A video that is put together already has nothing in its work folder any more.
        let which = match which {
            Which::Apart(_) if is_whole(&now.item, false) => Which::Own,
            w => w,
        };
        let path = match (&which, now.whole) {
            (Which::Own, true) => now.item.path(),
            (Which::Torrent { .. }, _) => own,
            (Which::Apart(_), _) if own.is_file() => own,
            _ => now.part_path().ok_or_else(|| anyhow!(TOO_EARLY))?,
        };
        let file = match File::open(&path) {
            Ok(f) if f.metadata()?.is_file() => f,
            Ok(_) => bail!(NOT_YET),
            Err(_) if now.whole => bail!(GONE),
            Err(_) => bail!(TOO_EARLY),
        };
        Ok(Part {
            which,
            file,
            turns: Default::default(),
            whole: AtomicBool::new(now.whole),
            reader: Mutex::default(),
            length: OnceLock::new(),
        })
    }

    /// Has the torrent bring this file's pieces from where it is read.
    pub(super) async fn play_read_along(&self, part: &Part) -> Result<()> {
        let Which::Torrent { hash, file, .. } = &part.which else {
            return Ok(());
        };
        if part.whole.load(Ordering::Relaxed) {
            return Ok(());
        }
        let engine = self.torrent_engine().await?;
        if !engine.is_managed(hash) {
            bail!(TOO_EARLY);
        }
        // It may look through a big file that is there already.
        let reader = tokio::time::timeout(STARTS, engine.read_along(hash, *file)).await;
        let reader = reader.map_err(|_| anyhow!(TOO_EARLY))??;
        *part.reader.lock() = Some(Arc::new(reader));
        Ok(())
    }

    /// Whether the bytes of a file at `at` can be read.
    pub(crate) fn play_there(&self, id: &str, part: &Part, at: u64) -> There {
        let now = self.play_now(id, &part.which);
        let size = part.whole_size(now.as_ref());
        if part.deleted() {
            return There::Gone;
        }
        if let Some(size) = size {
            return match size.saturating_sub(at) {
                0 => There::End,
                n => There::Bytes(n),
            };
        }
        let Some(now) = now.filter(|n| !n.left) else {
            return There::Gone;
        };
        if now.size(&part.which).is_some_and(|size| at >= size) {
            return There::End;
        }
        if let Some(r) = now.ranges().into_iter().find(|r| r.contains(&at)) {
            return There::Bytes(r.end - at);
        }
        match part.brings(&now) {
            Some(b) => There::Coming(b),
            None => There::Resting,
        }
    }

    /// Tells the download where the reader is; `None`: nobody reads any more.
    pub(super) fn play_tell(&self, id: &str, part: &Part, at: Option<u64>) {
        let Some(at) = at else {
            part.let_go();
            if let Some(h) = self.play_now(id, &part.which).and_then(|n| n.handle) {
                h.watch(None, false);
            }
            return;
        };
        let brings = self.play_now(id, &part.which);
        if let Some(b) = brings.and_then(|n| part.brings(&n)) {
            b.watch(at, false);
        }
    }

    /// One of the film's files is waited for: the others let it go first.
    pub(super) fn play_let_first(&self, id: &str, parts: &[Part], first: usize) {
        for (_, p) in parts.iter().enumerate().filter(|(i, _)| *i != first) {
            let now = self.play_now(id, &p.which);
            if let Some(b) = now.and_then(|n| p.brings(&n)) {
                b.waits(None);
            }
        }
    }

    /// Whether a request for this place would never be answered.
    pub(crate) fn play_out_of_reach(&self, id: &str, part: &Part, at: u64, soon: u64) -> bool {
        let there = |now: &Now| now.ranges().first().map_or(0, |r| r.end);
        self.play_now(id, &part.which)
            .is_some_and(|now| !now.seekable(&part.which) && there(&now) + soon < at)
    }

    pub(crate) fn play_size(&self, id: &str, part: &Part) -> Option<u64> {
        let now = self.play_now(id, &part.which);
        part.whole_size(now.as_ref())
            .or_else(|| now?.size(&part.which))
    }

    pub(super) fn play_seekable(&self, id: &str, part: &Part) -> bool {
        self.play_now(id, &part.which)
            .is_some_and(|now| now.seekable(&part.which))
    }

    /// What of the file is there, and its size. `None`: it is gone.
    pub(super) fn play_ranges(&self, id: &str, part: &Part) -> Option<Has> {
        let now = self.play_now(id, &part.which);
        let whole = part.whole_size(now.as_ref());
        if part.deleted() {
            return None;
        }
        if let Some(size) = whole {
            let all = 0..size;
            return Some(Has {
                ranges: vec![all],
                size: Some(size),
                whole: true,
            });
        }
        let now = now.filter(|n| !n.left)?;
        Some(Has {
            ranges: now.ranges(),
            size: now.size(&part.which),
            whole: false,
        })
    }
}

/// What there is of a file.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Has {
    pub ranges: Vec<Range<u64>>,
    pub size: Option<u64>,
    pub whole: bool,
}

/// What can be watched of a film in several files: the places all of them have. A place is told
/// by its share of the file; the sizes together stand for the film's.
pub(super) fn together(files: Vec<Has>) -> Has {
    if let [_] = files.as_slice() {
        return files.into_iter().next().expect("one");
    }
    let whole = files.iter().all(|f| f.whole);
    let Some(size) = files.iter().map(|f| f.size).sum::<Option<u64>>() else {
        return Has {
            ranges: Vec::new(),
            size: None,
            whole,
        };
    };
    let first = 0..size;
    let ranges = files.iter().fold(vec![first], |all, f| {
        let own = f.size.unwrap_or(0).max(1);
        let to = |at: u64| (u128::from(at) * u128::from(size) / u128::from(own)) as u64;
        let there: Vec<_> = f.ranges.iter().map(|r| to(r.start)..to(r.end)).collect();
        both(&all, &there)
    });
    Has {
        ranges,
        size: Some(size),
        whole,
    }
}

/// Where two ordered lists of ranges overlap.
pub(super) fn both(a: &[Range<u64>], b: &[Range<u64>]) -> Vec<Range<u64>> {
    let (mut i, mut k, mut out) = (0, 0, Vec::new());
    while let (Some(x), Some(y)) = (a.get(i), b.get(k)) {
        let over = x.start.max(y.start)..x.end.min(y.end);
        if over.start < over.end {
            out.push(over);
        }
        if x.end < y.end { i += 1 } else { k += 1 }
    }
    out
}

impl Part {
    #[cfg(test)]
    pub fn of(file: File) -> Self {
        Self {
            which: Which::Own,
            file,
            turns: Default::default(),
            whole: AtomicBool::new(false),
            reader: Mutex::default(),
            length: OnceLock::new(),
        }
    }

    /// Nobody reads it any more: a torrent goes on in its own order.
    pub(super) fn let_go(&self) {
        self.reader.lock().take();
    }

    /// What brings the file right now, if anything does.
    fn brings(&self, now: &Now) -> Option<Brings> {
        match &now.handle {
            Some(h) => (!h.is_finished()).then(|| Brings::Engine(h.clone())),
            None if now.item.status.is_active() => self.reader.lock().clone().map(Brings::Torrent),
            None => None,
        }
    }

    /// The size of a file that is all there; one that was stays so, whatever becomes of its entry.
    fn whole_size(&self, now: Option<&Now>) -> Option<u64> {
        if now.is_some_and(|n| n.whole) {
            self.whole.store(true, Ordering::Relaxed);
            // It would keep the finished torrent's files open.
            self.let_go();
        }
        let whole = self.whole.load(Ordering::Relaxed);
        whole.then(|| self.file.metadata().map_or(0, |m| m.len()))
    }

    /// Whether the file was deleted; it can still be read here, but nobody would know why. A
    /// video's streams are deleted once it is put together, and go on until the window closes.
    fn deleted(&self) -> bool {
        if matches!(self.which, Which::Apart(_)) && self.whole.load(Ordering::Relaxed) {
            return false;
        }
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
        if let Some(Some(length)) = self.length.get() {
            length.put_into(at, &mut buf);
        }
        Ok(buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn has(ranges: &[Range<u64>], size: u64) -> Has {
        Has {
            ranges: ranges.to_vec(),
            size: Some(size),
            whole: ranges.len() == 1 && ranges[0].start == 0 && ranges[0].end == size,
        }
    }

    #[test]
    fn a_film_in_two_files_is_there_where_both_are() {
        let one = has(&[0..10, 50..60], 100);
        assert_eq!(together(vec![one.clone()]), one);
        // The sound is a tenth as big: its first half, and its last tenth.
        let sound = has(&[0..5, 9..10], 10);
        let now = together(vec![has(&[0..20, 40..70, 95..100], 100), sound]);
        assert_eq!(now.size, Some(110));
        assert_eq!(now.ranges, [0..22, 44..55, 104..110]);
        assert!(!now.whole);
        // Both whole, in one piece.
        let first = 0..100;
        let second = 0..7;
        let now = together(vec![has(&[first], 100), has(&[second], 7)]);
        assert!(now.whole && now.ranges.len() == 1 && now.ranges[0] == (0..107));
        // One whose size nobody knows says nothing about the film.
        let mut open = has(&[0..5, 6..7], 10);
        open.size = None;
        assert!(together(vec![one, open]).ranges.is_empty());
    }
}
