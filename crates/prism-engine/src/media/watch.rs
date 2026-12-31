//! Watching a stream while it comes. Its segments lie in the work folder as files of their own;
//! here is what there is, how long each lasts, and which one is wanted next.

use std::collections::VecDeque;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::{MediaPlan, seg_file};
use crate::resume::ResumeState;

/// The tracks of a stream, written into its work folder: whoever opens a paused stream has no
/// other way to know how long its segments last.
const LIST: &str = "tracks.json";
/// The segments whose place is watched, and those this far behind it, are left to whoever
/// already fetches them.
const NEAR: f64 = 20.0;

/// A segment of a stream, as far as playing it goes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamSegment {
    /// How long it plays.
    pub length: Duration,
    /// The track's header, for the segments that follow; it lasts nothing.
    pub init: bool,
    /// Its times or its coding have nothing to do with the segment before.
    pub cut: bool,
}

/// A track of a stream: the picture (perhaps with sound), or the sound alone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamTrack {
    /// `ts`, `mp4`, `m4a`, `aac`.
    pub ext: String,
    /// In their order, headers among them.
    pub segments: Vec<StreamSegment>,
}

/// Each track in one piece, and where its segments begin.
type Pieces = Arc<Vec<(File, Vec<u64>)>>;

/// What there is of a stream (HLS, DASH) on the disk.
#[derive(Debug)]
pub struct StreamFiles {
    tracks: Vec<StreamTrack>,
    work_dir: PathBuf,
    /// The work folder is deleted once the stream is put together; whoever watches reads on in
    /// these files, which stay open.
    kept: Mutex<Option<Pieces>>,
    watched: AtomicBool,
    /// The download is over.
    settled: AtomicBool,
}

impl StreamFiles {
    /// `None`: a player couldn't follow this stream.
    pub(super) fn new(plan: &MediaPlan, work_dir: &Path) -> Option<Arc<Self>> {
        let tracks: Vec<StreamTrack> = plan
            .tracks
            .iter()
            .map(|t| StreamTrack {
                ext: t.ext.into(),
                segments: t.segments.iter().map(|s| s.shown.clone()).collect(),
            })
            .collect();
        let playable = plan
            .tracks
            .iter()
            .all(|t| t.plays && !t.segments.is_empty());
        if !playable || !tracks.iter().all(StreamTrack::lasts) {
            return None;
        }
        if let Ok(list) = serde_json::to_vec(&tracks)
            && let Err(e) = std::fs::write(work_dir.join(LIST), list)
        {
            tracing::debug!("the stream's tracks weren't noted: {e}");
        }
        Some(Self::of(tracks, work_dir.to_path_buf()))
    }

    /// Of a stream that rests, from what an earlier run left.
    pub fn left(resume: &ResumeState) -> Option<Arc<Self>> {
        let dir = resume.media.as_ref()?.work_dir.clone();
        let list = std::fs::read(dir.join(LIST)).ok()?;
        Some(Self::of(serde_json::from_slice(&list).ok()?, dir))
    }

    fn of(tracks: Vec<StreamTrack>, work_dir: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            tracks,
            work_dir,
            kept: Mutex::default(),
            watched: AtomicBool::new(false),
            settled: AtomicBool::new(false),
        })
    }

    fn kept(&self) -> Option<Pieces> {
        self.kept.lock().expect("kept tracks").clone()
    }

    /// The stream's tracks, the picture first.
    pub fn tracks(&self) -> &[StreamTrack] {
        &self.tracks
    }

    /// Which segments of each track are there.
    pub fn there(&self) -> Vec<Vec<bool>> {
        let whole = self.is_whole();
        let mut all: Vec<Vec<bool>> = self
            .tracks
            .iter()
            .map(|t| vec![whole; t.segments.len()])
            .collect();
        if !whole {
            for e in std::fs::read_dir(&self.work_dir)
                .into_iter()
                .flatten()
                .flatten()
            {
                let name = e.file_name();
                let place = name
                    .to_str()
                    .and_then(|n| n.strip_prefix("seg-")?.strip_suffix(".bin")?.parse().ok())
                    .and_then(|n| self.place(n));
                if let Some((t, s)) = place {
                    all[t][s] = true;
                }
            }
        }
        all
    }

    fn place(&self, mut global: usize) -> Option<(usize, usize)> {
        for (t, track) in self.tracks.iter().enumerate() {
            if global < track.segments.len() {
                return Some((t, global));
            }
            global -= track.segments.len();
        }
        None
    }

    /// A segment's number among those of all tracks.
    pub(super) fn global(&self, track: usize, segment: usize) -> Option<usize> {
        let own = self.tracks.get(track)?.segments.len();
        let before = self.tracks[..track].iter();
        let before: usize = before.map(|t| t.segments.len()).sum();
        (segment < own).then_some(before + segment)
    }

    /// A segment's bytes; `None` while it isn't there.
    pub fn read(&self, track: usize, segment: usize) -> io::Result<Option<Vec<u8>>> {
        let Some(global) = self.global(track, segment) else {
            return Ok(None);
        };
        if !self.is_whole() {
            match std::fs::read(seg_file(&self.work_dir, global)) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                read => return read.map(Some),
            }
        }
        // Put together a moment ago, perhaps.
        let kept = self.kept();
        let Some((file, starts)) = kept.as_ref().and_then(|k| k.get(track)) else {
            return Ok(None);
        };
        let Some((from, to)) = starts.get(segment).zip(starts.get(segment + 1)) else {
            return Ok(None);
        };
        read_at(file, *from, (to - from) as usize).map(Some)
    }

    /// Whether the segments are all there and stay so, whatever becomes of the download.
    pub fn is_whole(&self) -> bool {
        self.kept().is_some()
    }

    /// Somebody watches, and reads on after the stream is put together.
    pub fn watch(&self) {
        self.watched.store(true, Ordering::SeqCst);
    }

    /// Nobody does any more.
    pub fn leave(&self) {
        self.watched.store(false, Ordering::SeqCst);
        self.tidy();
    }

    /// The tracks are in one file each now, `segments` long each.
    pub(super) fn keep(&self, files: &[PathBuf], segments: &[Vec<u64>]) {
        // Elsewhere an open file couldn't be moved to its place.
        if !cfg!(unix) {
            return;
        }
        let open = files.iter().zip(segments).map(|(f, sizes)| {
            let mut starts = vec![0];
            for s in sizes {
                starts.push(starts[starts.len() - 1] + s);
            }
            Ok((File::open(f)?, starts))
        });
        match open.collect::<io::Result<Vec<_>>>() {
            Ok(all) => *self.kept.lock().expect("kept tracks") = Some(Arc::new(all)),
            Err(e) => tracing::warn!("a stream can't be watched to its end: {e}"),
        }
    }

    /// The download is over.
    pub(super) fn settle(&self) {
        self.settled.store(true, Ordering::SeqCst);
        self.tidy();
    }

    /// With nobody watching, the tracks of a finished stream would only take up room.
    fn tidy(&self) {
        if self.settled.load(Ordering::SeqCst) && !self.watched.load(Ordering::SeqCst) {
            *self.kept.lock().expect("kept tracks") = None;
        }
    }
}

impl StreamTrack {
    /// Every segment says how long it lasts, and there is more than one: a track in a single
    /// piece shows nothing before the end.
    fn lasts(&self) -> bool {
        let shown = || self.segments.iter().filter(|s| !s.init);
        shown().count() > 1 && shown().all(|s| !s.length.is_zero())
    }

    /// When each segment begins, and the track's length after the last one.
    pub fn times(&self) -> Vec<Duration> {
        let mut at = Duration::ZERO;
        let mut all: Vec<Duration> = Vec::with_capacity(self.segments.len() + 1);
        for s in &self.segments {
            all.push(at);
            at += s.length;
        }
        all.push(at);
        all
    }
}

#[cfg(unix)]
fn read_at(file: &File, at: u64, size: usize) -> io::Result<Vec<u8>> {
    let mut data = vec![0; size];
    std::os::unix::fs::FileExt::read_exact_at(file, &mut data, at)?;
    Ok(data)
}

#[cfg(not(unix))]
fn read_at(_: &File, _: u64, _: usize) -> io::Result<Vec<u8>> {
    Err(io::ErrorKind::Unsupported.into())
}

/// The segments still to fetch. Nobody watches: in the order of the stream's tracks. Somebody
/// does: what comes at their place first, picture and sound side by side, and then what they
/// left behind.
#[derive(Debug, Default)]
pub(super) struct Queue {
    left: VecDeque<usize>,
    /// From when to when each segment lasts, in seconds; headers last nothing.
    times: Vec<(f64, f64)>,
    at: Option<f64>,
}

impl Queue {
    pub fn new(plan: &MediaPlan, done: &[bool]) -> Self {
        let times = plan.tracks.iter().flat_map(|t| {
            let mut at = 0.0;
            t.segments.iter().map(move |s| {
                let from = at;
                at += s.shown.length.as_secs_f64();
                (from, at)
            })
        });
        Self {
            left: (0..done.len()).filter(|i| !done[*i]).collect(),
            times: times.collect(),
            at: None,
        }
    }

    pub fn next(&mut self) -> Option<usize> {
        let Some(at) = self.at else {
            return self.left.pop_front();
        };
        // Headers come first of all: nothing shows without them.
        let rank = |i: usize| {
            let (from, to) = self.times[i];
            let turn = if from == to {
                0
            } else if to > at {
                1
            } else {
                2
            };
            (turn, from)
        };
        let best = (0..self.left.len()).min_by(|a, b| {
            let (a, b) = (rank(self.left[*a]), rank(self.left[*b]));
            a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
        })?;
        self.left.remove(best)
    }

    /// One that was let go for another.
    pub fn back(&mut self, segment: usize) {
        self.left.push_front(segment);
    }

    /// Says which place is watched. Gives how many of the segments that last there still wait
    /// for somebody to fetch them.
    pub fn watch(&mut self, segment: Option<usize>) -> usize {
        self.at = segment.map(|s| self.times[s].0);
        let Some(at) = self.at else { return 0 };
        let wanted = |i: &&usize| {
            let (from, to) = self.times[**i];
            from <= at && at < to || from == to
        };
        self.left.iter().filter(wanted).count()
    }

    /// From when to when a segment lasts.
    pub fn span(&self, segment: usize) -> (f64, f64) {
        self.times[segment]
    }

    /// Whether a segment that is being fetched is of use where it is watched.
    pub fn is_near(&self, segment: usize) -> bool {
        let (from, to) = self.times[segment];
        self.at
            .is_some_and(|at| from == to || to > at && from < at + NEAR)
    }
}

/// Lets go of a segment that is being fetched, so that a more urgent one gets the connection.
pub(super) type LetGo = Arc<tokio::sync::Notify>;

/// A segment that is being fetched.
#[derive(Debug, Clone, Default)]
pub(super) struct Active {
    /// What came of it.
    pub bytes: Arc<std::sync::atomic::AtomicU64>,
    pub let_go: LetGo,
    /// It was asked to.
    pub leaving: bool,
}

/// Which of the segments being fetched give way so that `wanted` others get a connection: the
/// ones with the least to lose.
pub(super) fn who_leaves(
    active: &mut std::collections::HashMap<usize, Active>,
    queue: &Mutex<Queue>,
    wanted: usize,
) {
    let leaving = active.values().filter(|a| a.leaving).count();
    let queue = queue.lock().expect("media queue");
    let mut far: Vec<(u64, usize)> = active
        .iter()
        .filter(|(i, a)| !a.leaving && !queue.is_near(**i))
        .map(|(i, a)| (a.bytes.load(Ordering::Relaxed), *i))
        .collect();
    far.sort_unstable();
    for (_, i) in far.into_iter().take(wanted.saturating_sub(leaving)) {
        if let Some(a) = active.get_mut(&i) {
            a.leaving = true;
            a.let_go.notify_one();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture of `n` segments with a header, and a sound of twice as many, half as long.
    fn plan(n: usize) -> MediaPlan {
        let segment = |secs: f64| super::super::MediaSegment {
            url: url::Url::parse("http://h/s").unwrap(),
            range: None,
            key: None,
            shown: StreamSegment {
                length: Duration::from_secs_f64(secs),
                init: secs == 0.0,
                cut: false,
            },
        };
        let track = |init: bool, n: usize, secs: f64| super::super::Track {
            id: secs.to_string(),
            ext: "mp4",
            plays: true,
            segments: init
                .then(|| segment(0.0))
                .into_iter()
                .chain((0..n).map(|_| segment(secs)))
                .collect(),
        };
        MediaPlan {
            kind: crate::request::MediaKind::Hls,
            tracks: vec![track(true, n, 6.0), track(false, 2 * n, 3.0)],
            name: "n".into(),
        }
    }

    #[test]
    fn nobody_watches_nothing_changes() {
        let mut done = vec![false; 31];
        (done[2], done[20]) = (true, true);
        let mut q = Queue::new(&plan(10), &done);
        let order: Vec<_> = std::iter::from_fn(|| q.next()).collect();
        let before: Vec<_> = (0..31).filter(|i| !done[*i]).collect();
        assert_eq!(order, before);
        // Also after somebody has watched for a while.
        let mut q = Queue::new(&plan(10), &done);
        assert!(!q.is_near(0));
        q.watch(Some(8));
        q.next();
        q.watch(None);
        let order: Vec<_> = std::iter::from_fn(|| q.next()).collect();
        assert_eq!(order, before[1..], "the header was taken");
    }

    #[test]
    fn what_lasts_where_it_is_watched_comes_first() {
        let mut q = Queue::new(&plan(10), &[false; 31]);
        // The picture's sixth segment: 30 to 36 s. In the sound, 11 to 30: 3 s each.
        assert_eq!(q.watch(Some(6)), 3, "with the header and one of the sound");
        let first: Vec<_> = (0..7).filter_map(|_| q.next()).collect();
        assert_eq!(first, [0, 6, 21, 22, 7, 23, 24]);
        assert!(q.is_near(6) && q.is_near(8) && !q.is_near(10) && !q.is_near(2));
        // To the end, and then what was left behind, again side by side.
        let rest: Vec<_> = std::iter::from_fn(|| q.next()).collect();
        assert_eq!(rest[..6], [8, 25, 26, 9, 27, 28]);
        assert_eq!(rest[9..13], [1, 11, 12, 2]);
        assert_eq!(rest.len() + first.len(), 31);
    }

    #[test]
    fn the_one_with_the_least_to_lose_gives_way() {
        let queue = Mutex::new(Queue::new(&plan(20), &[false; 61]));
        let mut active = std::collections::HashMap::new();
        for (i, bytes) in [(1, 900), (2, 100), (3, 500)] {
            let a = Active::default();
            a.bytes.store(bytes, Ordering::Relaxed);
            active.insert(i, a);
        }
        for i in [1, 2, 3] {
            queue.lock().unwrap().left.retain(|x| *x != i);
        }
        let leaving = |a: &std::collections::HashMap<usize, Active>| {
            let mut all: Vec<_> = a
                .iter()
                .filter(|(_, a)| a.leaving)
                .map(|(i, _)| *i)
                .collect();
            all.sort_unstable();
            all
        };
        // Watched where it is being fetched anyway: nobody goes.
        assert_eq!(queue.lock().unwrap().watch(Some(1)), 2, "header, sound");
        who_leaves(&mut active, &queue, 2);
        assert!(leaving(&active).is_empty());
        // Far away one goes for each that is wanted, and not again for the next call.
        queue.lock().unwrap().watch(Some(18));
        who_leaves(&mut active, &queue, 1);
        who_leaves(&mut active, &queue, 1);
        assert_eq!(leaving(&active), [2]);
        who_leaves(&mut active, &queue, 2);
        assert_eq!(leaving(&active), [2, 3]);
    }

    #[test]
    fn it_can_be_read_after_its_folder_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("w");
        std::fs::create_dir(&work).unwrap();
        let files = StreamFiles::new(&plan(2), &work).unwrap();
        for i in [0usize, 2, 3] {
            std::fs::write(seg_file(&work, i), format!("s{i}")).unwrap();
        }
        assert_eq!(
            files.there(),
            [vec![true, false, true], vec![true, false, false, false]]
        );
        assert_eq!(files.read(0, 2).unwrap().unwrap(), b"s2");
        assert!(files.read(0, 1).unwrap().is_none() && files.read(5, 0).unwrap().is_none());
        // Another run, or nobody's: it is found again from its folder.
        let mut resume: ResumeState = serde_json::from_value(serde_json::json!({
            "version": 1, "kind": "media", "url": "http://h/", "final_url": null, "part_path": work,
            "final_path": work, "total_size": null, "etag": null, "last_modified": null,
            "resumable": true, "segments": [],
        }))
        .unwrap();
        assert!(StreamFiles::left(&resume).is_none());
        resume.media = Some(crate::resume::MediaResumeState {
            kind: "hls".into(),
            tracks: vec![],
            segment_counts: vec![],
            completed: vec![],
            work_dir: work.clone(),
        });
        assert_eq!(StreamFiles::left(&resume).unwrap().tracks(), files.tracks());
        // Put together: two files, and the folder goes.
        let whole = [dir.path().join("a"), dir.path().join("b")];
        std::fs::write(&whole[0], "s0s1s2").unwrap();
        std::fs::write(&whole[1], "abbccc").unwrap();
        files.watch();
        files.keep(&whole, &[vec![2, 2, 2], vec![1, 2, 3, 0]]);
        files.settle();
        std::fs::remove_dir_all(&work).unwrap();
        if cfg!(unix) {
            whole.iter().for_each(|f| std::fs::remove_file(f).unwrap());
            assert!(files.is_whole() && files.there()[1].iter().all(|t| *t));
            assert_eq!(files.read(0, 1).unwrap().unwrap(), b"s1");
            assert_eq!(files.read(1, 2).unwrap().unwrap(), b"ccc");
        }
        files.leave();
        assert!(!files.is_whole() && files.read(0, 1).unwrap().is_none());
    }

    #[test]
    fn a_track_in_one_piece_or_without_times_isnt_followed() {
        let dir = tempfile::tempdir().unwrap();
        assert!(StreamFiles::new(&plan(1), dir.path()).is_none());
        let mut p = plan(3);
        p.tracks[1].segments[2].shown.length = Duration::ZERO;
        assert!(StreamFiles::new(&p, dir.path()).is_none());
        let mut p = plan(3);
        p.tracks[0].plays = false;
        assert!(StreamFiles::new(&p, dir.path()).is_none());
    }
}
