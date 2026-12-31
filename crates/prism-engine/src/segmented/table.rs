//! The segment table: dynamic work-stealing segmentation of one file.
//!
//! The file `[0, total)` is always partitioned into segments `[start, end)`. Each segment has
//! a receive frontier `pos` (bytes `[start, pos)` were received and handed to the writer) and a
//! durable frontier `written` (bytes `[start, written)` were written to the OS by the writer).
//!
//! * An idle worker first takes an unowned unfinished segment; otherwise it **splits** the
//!   owned segment that would finish last, so that both parts finish together: connections of
//!   one download often differ several times in speed, and halving would leave the slow one
//!   with work for long after everybody else is done. The cut is 4 KiB aligned; if the victim's
//!   current bounded request ends a little further on, it goes there, so the victim's socket
//!   survives. The victim's `end` shrinks; it notices on its next chunk. Both parts keep at
//!   least `min_split`, except at a slow connection, which is split down to [`MIN_TAIL`].
//! * When nothing can be split, an idle worker may **race** a slow tail segment: it downloads
//!   the same bytes from the current frontier (at once when its connection has stopped). Both participants write identical bytes to the
//!   same offsets, the frontier is the maximum of both, and whoever reaches `end` first
//!   finishes the segment; the other stops at its next chunk.
//! * While somebody **watches** the file ([`SegmentTable::watch`]), the place they are at comes
//!   before all of this: if no connection gets there soon, the one whose rest would be done last
//!   leaves its work and starts there. For a watcher that still has to wait one more is kept
//!   near the place, each a short stretch behind the other; and as long as they wait, the
//!   connections elsewhere hold back ([`crate::hold`]).
//!
//! A single mutex protects the table. It is taken once per received network chunk (tens of
//! kilobytes), which is negligible next to the copy and syscall costs of the data itself, and
//! it keeps every invariant trivially consistent (splits, races, flush accounting, snapshots).

use std::ops::Range;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::hold::Hold;
use crate::progress::{SegmentStatus, SegmentView};
use crate::resume::SegmentState;
use crate::speed::SpeedMeter;

/// Identifies a worker (connection) of one download.
pub(crate) type WorkerId = u32;

/// Split points are aligned to this many bytes.
pub(crate) const SPLIT_ALIGN: u64 = 4096;

/// Smallest part when the rest of a slow connection is split.
const MIN_TAIL: u64 = 64 * 1024;

/// A connection with this many seconds left is slow enough to split below `min_split`.
const SLOW_TAIL_SECS: f64 = 1.0;

/// ... if it is also at least this many times slower than the average connection, or than the
/// one that would help. When all are alike the line is the limit, and more connections would only fetch bytes twice.
const SLOWER_BY: u64 = 2;

/// Seconds the split may be later than ideal to let the victim finish its current request.
const KEEP_SOCKET_SECS: f64 = 0.5;

/// A connection that delivered nothing for this long has stopped, whatever its average says:
/// the smoothed speed needs many seconds to fall from fast to nothing.
const STALLED: Duration = Duration::from_secs(1);

/// How far beyond the watched place connections are brought together when one isn't enough.
pub(crate) const AHEAD: u64 = 16 * 1024 * 1024;

/// A connection this close before the watched place gets there soon enough, whatever its speed.
const SOON: u64 = 512 * 1024;

/// How much one connection near the watched place fetches before the next one's part begins: the
/// reader comes to all of them soon.
const STEP: u64 = 1024 * 1024;

/// End marker of a segment whose size is unknown (no `Content-Length`).
pub(crate) const UNKNOWN_END: u64 = u64::MAX;

#[derive(Debug)]
struct Seg {
    start: u64,
    pos: u64,
    end: u64,
    /// End of the owner's current request (split hint), 0 = none.
    req_end: u64,
    written: u64,
    /// A flushed range beyond `written` (from a race participant), merged once contiguous.
    extra: Option<(u64, u64)>,
    owner: Option<WorkerId>,
    racer: Option<WorkerId>,
    retrying: bool,
    failed: bool,
    received: u64,
    /// `received` at the last tick that saw it grow, and when that was.
    last_growth: Option<(u64, Instant)>,
    stalled: bool,
    meter: SpeedMeter,
    peak_rate: u64,
}

impl Seg {
    fn new(start: u64, pos: u64, end: u64) -> Self {
        Seg {
            start,
            pos,
            end,
            req_end: 0,
            written: pos,
            extra: None,
            owner: None,
            racer: None,
            retrying: false,
            failed: false,
            received: 0,
            last_growth: None,
            stalled: false,
            meter: SpeedMeter::default(),
            peak_rate: 0,
        }
    }

    fn remaining(&self) -> u64 {
        self.end.saturating_sub(self.pos)
    }

    fn done(&self) -> bool {
        self.pos >= self.end
    }

    /// The connection's speed for sharing out work: next to nothing once it has stopped
    /// (0 = not known yet).
    fn rate(&self) -> u64 {
        if self.stalled { 1 } else { self.meter.rate() }
    }

    /// Hands the segment to a connection that ran at `speed` so far.
    fn give_to(&mut self, worker: WorkerId, speed: u64) {
        self.owner = Some(worker);
        self.last_growth = None;
        self.stalled = false;
        self.meter.assume(speed);
    }
}

/// A unit of work handed to a worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Assignment {
    /// Segment index (stable for the lifetime of the table).
    pub seg: usize,
    /// Where the worker starts receiving.
    pub cursor: u64,
    /// `true` if this is a duplicate race on a slow tail.
    pub race: bool,
}

/// How an assignment was obtained (for events).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AcquireKind {
    /// An unowned segment (initial or released).
    Unowned,
    /// A new piece `[at, end)` split from another segment.
    Split { at: u64, end: u64 },
    /// A race on `[cursor, end)`.
    Race { end: u64 },
}

/// Result of [`SegmentTable::advance`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Advance {
    /// Bytes of the chunk (from its start) that belong to the segment and must be written.
    pub accept: u64,
    /// New bytes credited to the download (0 when a race partner was ahead).
    pub progressed: u64,
    /// The worker must stop this assignment after writing `accept` bytes.
    pub stop: bool,
}

struct Inner {
    segs: Vec<Seg>,
    total: Option<u64>,
    min_split: u64,
    splittable: bool,
    watched: Watched,
    hold: Hold,
}

/// A place in the file somebody reads while it is being fetched (a film that is watched).
#[derive(Debug, Default)]
struct Watched {
    at: Option<u64>,
    /// How many connections besides the first are kept near it, because it had to wait.
    helpers: usize,
    /// Told to leave its work for the watched place at its next chunk.
    gives_way: Option<WorkerId>,
}

/// Thread-safe segment table of one download.
pub(crate) struct SegmentTable {
    inner: Mutex<Inner>,
    downloaded: AtomicU64,
    /// [`Watched::at`], for the writer, which asks at every chunk. `u64::MAX`: nobody watches.
    watched_at: AtomicU64,
    /// Changes whenever something was written.
    written: tokio::sync::watch::Sender<u64>,
    /// Somebody has waited for a place; without that nobody ever holds back.
    held: AtomicBool,
}

/// A connection's place, as [`Hold`] wants it.
fn span_of(cursor: u64) -> (f64, f64) {
    (cursor as f64, cursor as f64 + 1.0)
}

fn align_down(v: u64) -> u64 {
    v / SPLIT_ALIGN * SPLIT_ALIGN
}

fn align_up(v: u64) -> u64 {
    // Saturates within 4 KiB of `u64::MAX` instead of overflowing: a split hint that high lies
    // past every segment end, so the split falls back to the midpoint.
    v.div_ceil(SPLIT_ALIGN).saturating_mul(SPLIT_ALIGN)
}

/// Seconds needed to transfer `bytes` at `rate` (rate 0 = effectively infinite time).
fn eta_secs(bytes: u64, rate: u64) -> f64 {
    if rate == 0 {
        f64::INFINITY
    } else {
        bytes as f64 / rate as f64
    }
}

impl SegmentTable {
    /// A fresh table: one unowned segment covering the file. `total = None` means unknown size
    /// (single stream until EOF). `splittable = false` disables splitting and racing.
    pub(crate) fn new(total: Option<u64>, min_split: u64, splittable: bool) -> Self {
        let end = total.unwrap_or(UNKNOWN_END);
        Self {
            inner: Mutex::new(Inner {
                segs: vec![Seg::new(0, 0, end)],
                total,
                min_split: min_split.max(SPLIT_ALIGN),
                splittable: splittable && total.is_some(),
                watched: Watched::default(),
                hold: Hold::default(),
            }),
            downloaded: AtomicU64::new(0),
            watched_at: AtomicU64::new(u64::MAX),
            held: AtomicBool::new(false),
            written: Default::default(),
        }
    }

    /// Rebuilds a table from persisted segments (already validated to partition the file).
    pub(crate) fn from_states(states: &[SegmentState], total: u64, min_split: u64) -> Self {
        let mut sorted = states.to_vec();
        sorted.sort_by_key(|s| s.start);
        let segs: Vec<Seg> = sorted
            .iter()
            .map(|s| Seg::new(s.start, s.pos, s.end))
            .collect();
        let downloaded = segs.iter().map(|s| s.pos - s.start).sum();
        Self {
            inner: Mutex::new(Inner {
                segs,
                total: Some(total),
                min_split: min_split.max(SPLIT_ALIGN),
                splittable: true,
                watched: Watched::default(),
                hold: Hold::default(),
            }),
            downloaded: AtomicU64::new(downloaded),
            watched_at: AtomicU64::new(u64::MAX),
            held: AtomicBool::new(false),
            written: Default::default(),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().expect("segment table lock poisoned")
    }

    /// Total size, if known.
    pub(crate) fn total(&self) -> Option<u64> {
        self.lock().total
    }

    /// Bytes received so far (unique bytes; races are not double counted).
    pub(crate) fn downloaded(&self) -> u64 {
        self.downloaded.load(Ordering::Relaxed)
    }

    /// `true` when every byte was received.
    pub(crate) fn all_done(&self) -> bool {
        self.lock().segs.iter().all(Seg::done)
    }

    /// Bytes not yet received (`None` when the size is unknown).
    pub(crate) fn remaining(&self) -> Option<u64> {
        let g = self.lock();
        g.total?;
        Some(g.segs.iter().map(Seg::remaining).sum())
    }

    /// Claims a specific unowned segment for `worker` (used for the first request on resume).
    pub(crate) fn claim(&self, seg: usize, worker: WorkerId) -> Option<Assignment> {
        let mut g = self.lock();
        let s = g.segs.get_mut(seg)?;
        if s.owner.is_some() || s.done() {
            return None;
        }
        s.owner = Some(worker);
        s.failed = false;
        Some(Assignment {
            seg,
            cursor: s.pos,
            race: false,
        })
    }

    /// Index of the first unfinished segment by offset.
    pub(crate) fn first_pending(&self) -> Option<usize> {
        let g = self.lock();
        g.segs
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.done())
            .min_by_key(|(_, s)| s.start)
            .map(|(i, _)| i)
    }

    /// `(start, pos, end)` of a segment.
    pub(crate) fn bounds(&self, seg: usize) -> (u64, u64, u64) {
        let g = self.lock();
        let s = &g.segs[seg];
        (s.start, s.pos, s.end)
    }

    /// Whether a new worker would find something to do (unowned work, a splittable segment,
    /// or — with `allow_race` — a slow tail worth racing).
    pub(crate) fn has_work(&self, allow_race: bool) -> bool {
        let g = self.lock();
        if g.segs.iter().any(|s| s.owner.is_none() && !s.done()) {
            return true;
        }
        if !g.splittable {
            return false;
        }
        Self::split_candidate(&g, 0, allow_race).is_some()
            || (allow_race && Self::race_candidate(&g).is_some())
    }

    /// [`Self::acquire_at`] for a worker that has not measured its speed yet.
    pub(crate) fn acquire(
        &self,
        worker: WorkerId,
        allow_race: bool,
    ) -> Option<(Assignment, AcquireKind)> {
        self.acquire_at(worker, 0, allow_race)
    }

    /// Finds work for an idle `worker` whose connection last ran at `speed` bytes/s (0 = not
    /// known yet). See the module docs for the policy.
    pub(crate) fn acquire_at(
        &self,
        worker: WorkerId,
        speed: u64,
        allow_race: bool,
    ) -> Option<(Assignment, AcquireKind)> {
        let mut g = self.lock();
        // 0. The place somebody is watching.
        if let Some(got) = Self::acquire_watched(&mut g, worker, speed) {
            return Some(got);
        }
        // 1. Unowned unfinished segment with the largest remainder.
        if let Some((i, _)) = g
            .segs
            .iter()
            .enumerate()
            .filter(|(_, s)| s.owner.is_none() && !s.done())
            .max_by_key(|(_, s)| s.remaining())
        {
            let s = &mut g.segs[i];
            s.give_to(worker, speed);
            s.failed = false;
            s.req_end = 0;
            return Some((
                Assignment {
                    seg: i,
                    cursor: s.pos,
                    race: false,
                },
                AcquireKind::Unowned,
            ));
        }
        if !g.splittable {
            return None;
        }
        // 2. Split the segment that would finish last. The rest of a connection that has almost
        // stopped is raced instead (3.): it may never deliver even a small part.
        let racing = allow_race.then(|| Self::race_candidate(&g)).flatten();
        if let Some((i, rate, least)) = Self::split_candidate(&g, speed, allow_race)
            && (racing.is_none() || g.segs[i].remaining() >= 2 * g.min_split)
        {
            let (pos, end, req_end) = {
                let s = &g.segs[i];
                (s.pos, s.end, s.req_end)
            };
            let left = end - pos;
            // The victim keeps the share it can fetch while the worker fetches the other one.
            let keep = if rate > 0 && speed > 0 {
                (left as f64 * (rate as f64 / (rate as f64 + speed as f64))) as u64
            } else {
                left / 2
            };
            let at = align_down(pos + keep.clamp(least, left - least));
            let hint = align_up(req_end);
            // Prefer splitting behind the victim's in-flight request (keeps its socket alive),
            // unless waiting for that request is what would hold up the end.
            let in_time = rate == 0
                || speed == 0
                || eta_secs(hint.saturating_sub(pos), rate)
                    <= eta_secs(end.saturating_sub(at), speed) + KEEP_SOCKET_SECS;
            let at = if hint > at && hint < end && end - hint >= least && in_time {
                hint
            } else {
                at
            };
            if at > pos && at < end {
                g.segs[i].end = at;
                let mut piece = Seg::new(at, at, end);
                piece.give_to(worker, speed);
                g.segs.push(piece);
                let idx = g.segs.len() - 1;
                return Some((
                    Assignment {
                        seg: idx,
                        cursor: at,
                        race: false,
                    },
                    AcquireKind::Split { at, end },
                ));
            }
        }
        // 3. Race a slow tail.
        if let Some(i) = racing {
            let s = &mut g.segs[i];
            s.racer = Some(worker);
            let end = s.end;
            return Some((
                Assignment {
                    seg: i,
                    cursor: s.pos,
                    race: true,
                },
                AcquireKind::Race { end },
            ));
        }
        None
    }

    /// Somebody reads the file at `at` while it is being fetched, or nobody any more. If no
    /// connection gets there soon, one leaves its work for it. `hungry`: the reader has to wait
    /// although one is on its way; one more comes to help, and stays near while it is watched.
    pub(crate) fn watch(&self, at: Option<u64>, hungry: bool) {
        self.watched_at
            .store(at.unwrap_or(u64::MAX), Ordering::Relaxed);
        let mut g = self.lock();
        if !g.splittable {
            return;
        }
        g.watched.at = at;
        g.watched.helpers = match at {
            None => 0,
            Some(_) => {
                let all = g.segs.iter().filter(|s| s.owner.is_some()).count();
                (g.watched.helpers + usize::from(hungry)).min(all.saturating_sub(1))
            }
        };
        let Some((_, goal)) = Self::wanted(&g) else {
            g.watched.gives_way = None;
            return;
        };
        // One that was told so already goes to the place that is watched when it stops; but one
        // that no longer gets anything never reads that it was told.
        let works = |s: &&Seg| !s.done() && !s.stalled && !s.retrying;
        let told = g.watched.gives_way;
        if told.is_some() && g.segs.iter().filter(works).any(|s| s.owner == told) {
            return;
        }
        let from = at.unwrap_or(goal).saturating_sub(SOON);
        let near = from..goal.saturating_add(AHEAD);
        let last = g
            .segs
            .iter()
            .filter(|s| works(s) && !near.contains(&s.pos))
            .filter_map(|s| {
                // One that has brought nothing yet may still be refused: only when all are new.
                let rate = s.rate();
                Some((s.owner?, rate > 0, eta_secs(s.remaining(), rate.max(1))))
            })
            .max_by(|a, b| a.1.cmp(&b.1).then(a.2.total_cmp(&b.2)));
        g.watched.gives_way = last.map(|(w, ..)| w);
    }

    /// The reader waits for this byte, or (`None`) for one of the film's other file; to be said
    /// again as long as they do. Whether connections elsewhere hold back for it.
    pub(crate) fn waits(&self, at: Option<u64>) -> bool {
        self.held.store(true, Ordering::Relaxed);
        let mut g = self.lock();
        let now = Instant::now();
        match at {
            Some(at) if g.splittable => {
                // One that gets there soon, as `wanted` sees it, is what is waited for.
                let comes = |s: &&Seg| {
                    let there = s.owner.is_some() && s.pos <= at && at < s.end;
                    there && at - s.pos < SOON.max(s.rate())
                };
                let from = g.segs.iter().find(comes).map_or(at, |s| s.pos);
                let near = (from as f64, at.saturating_add(STEP) as f64);
                g.hold.ask(now, near)
            }
            Some(_) => false,
            None => {
                g.hold.ask_for_other(now);
                false
            }
        }
    }

    /// Whether the connection at this byte lets what the reader waits for go first.
    pub(crate) fn holds(&self, cursor: u64) -> bool {
        // Asked at every chunk.
        self.held.load(Ordering::Relaxed) && self.lock().hold.holds(Instant::now(), span_of(cursor))
    }

    /// Whether `worker` should leave its work: see [`Self::watch`].
    pub(crate) fn gives_way(&self, worker: WorkerId) -> bool {
        // Asked at every chunk.
        if self.watched_at.load(Ordering::Relaxed) == u64::MAX {
            return false;
        }
        self.lock().watched.gives_way == Some(worker)
    }

    /// Whether what arrives here is waited for, so that it shouldn't lie in a buffer.
    pub(crate) fn is_waited_for(&self, offset: u64) -> bool {
        let at = self.watched_at.load(Ordering::Relaxed);
        at != u64::MAX && offset.saturating_add(SOON) > at && offset < at.saturating_add(AHEAD)
    }

    /// Where work for the watched place is: the segment and the byte in it. Nothing when enough
    /// is on its way.
    ///
    /// Goes through the file from the watched place on, as the reader will: past what is there and
    /// past what the connections near it fetch next, to the first stretch nobody is at.
    fn wanted(g: &Inner) -> Option<(usize, u64)> {
        let at = g.watched.at?;
        // Where one stands still a second one fetches the same bytes; a third wouldn't help.
        let busy = |s: &Seg| s.owner.is_some() && (s.racer.is_some() || !s.stalled && !s.retrying);
        let holding = |x: u64| {
            let here = |(_, s): &(usize, &Seg)| s.start <= x && x < s.end;
            g.segs.iter().enumerate().find(here)
        };
        let (mut x, mut goal) = (at, None);
        while let Some((i, s)) = holding(x) {
            if x < s.pos {
                x = s.pos;
                continue;
            }
            let first = goal.is_none();
            let goal = *goal.get_or_insert(x);
            if x >= goal.saturating_add(AHEAD) {
                return None;
            }
            let reach = if first { SOON } else { STEP }.max(s.rate());
            if busy(s) && x - s.pos < reach {
                x = s.pos + STEP.max(s.rate());
                continue;
            }
            if first {
                return Some((i, x));
            }
            let near = |s: &&Seg| busy(s) && !s.done() && s.end > goal && s.pos < goal + AHEAD;
            let helping = g.segs.iter().filter(near).count();
            return (helping < 1 + g.watched.helpers).then_some((i, x));
        }
        None
    }

    /// Takes the work [`Self::wanted`] finds: from its byte to the end of its segment.
    fn acquire_watched(
        g: &mut Inner,
        worker: WorkerId,
        speed: u64,
    ) -> Option<(Assignment, AcquireKind)> {
        if !g.splittable {
            return None;
        }
        let wanted = Self::wanted(g);
        if g.watched.gives_way == Some(worker) || wanted.is_none() {
            g.watched.gives_way = None;
        }
        let (i, from) = wanted?;
        // Whoever comes first; the other one can go on.
        g.watched.gives_way = None;
        let s = &mut g.segs[i];
        let (end, at) = (s.end, align_down(from));
        if at <= s.pos {
            if s.owner.is_some() {
                // Its connection stands still exactly where the reader waits.
                s.racer = Some(worker);
                let kind = AcquireKind::Race { end };
                return Some((
                    Assignment {
                        seg: i,
                        cursor: s.pos,
                        race: true,
                    },
                    kind,
                ));
            }
            s.give_to(worker, speed);
            s.failed = false;
            s.req_end = 0;
            return Some((
                Assignment {
                    seg: i,
                    cursor: s.pos,
                    race: false,
                },
                AcquireKind::Unowned,
            ));
        }
        s.end = at;
        let mut piece = Seg::new(at, at, end);
        piece.give_to(worker, speed);
        g.segs.push(piece);
        Some((
            Assignment {
                seg: g.segs.len() - 1,
                cursor: at,
                race: false,
            },
            AcquireKind::Split { at, end },
        ))
    }

    /// How many bytes from `at` on are written without a gap.
    pub(crate) fn written_from(&self, at: u64) -> u64 {
        let all = self.written_ranges();
        let here = all.iter().find(|r| r.contains(&at));
        here.map_or(0, |r| r.end - at)
    }

    /// What is written, in order and joined.
    pub(crate) fn written_ranges(&self) -> Vec<Range<u64>> {
        let mut all: Vec<Range<u64>> = Vec::new();
        for s in self.durable_states() {
            match all.last_mut() {
                _ if s.pos == s.start => {}
                Some(last) if last.end == s.start => last.end = s.pos,
                _ => all.push(s.start..s.pos),
            }
        }
        all
    }

    /// Changes whenever something was written.
    pub(crate) fn written_changed(&self) -> tokio::sync::watch::Receiver<u64> {
        self.written.subscribe()
    }

    #[cfg(test)]
    fn seg_of(&self, worker: WorkerId) -> Option<usize> {
        self.lock()
            .segs
            .iter()
            .position(|s| s.owner == Some(worker))
    }

    /// The owned segment that would finish last and is worth splitting for a worker that runs at
    /// `speed` (0 = not known), its own connection's speed (0 = not known yet) and the least
    /// either part must keep. `tails` allows splitting the rest of a slow connection below
    /// `min_split`; off when a speed limit makes it slow, as more connections would not help then.
    fn split_candidate(g: &Inner, speed: u64, tails: bool) -> Option<(usize, u64, u64)> {
        // A connection that has just started counts as an average one.
        let (sum, n) = g
            .segs
            .iter()
            .filter(|s| s.owner.is_some() && !s.stalled && s.meter.rate() > 0)
            .fold((0u64, 0u64), |(sum, n), s| {
                (sum.saturating_add(s.meter.rate()), n + 1)
            });
        let average = sum.checked_div(n).unwrap_or(0).max(1);
        g.segs
            .iter()
            .enumerate()
            .filter(|(_, s)| s.owner.is_some() && s.racer.is_none())
            .filter_map(|(i, s)| {
                let (left, rate) = (s.remaining(), s.rate());
                let slow_tail = tails
                    && rate > 0
                    && rate.saturating_mul(SLOWER_BY) <= average.max(speed)
                    && left >= 2 * MIN_TAIL
                    && eta_secs(left, rate) > SLOW_TAIL_SECS;
                let least = if slow_tail {
                    MIN_TAIL.min(g.min_split)
                } else {
                    g.min_split
                };
                (left >= 2 * least).then(|| {
                    let secs = eta_secs(left, if rate > 0 { rate } else { average });
                    (i, rate, least, secs)
                })
            })
            .max_by(|a, b| a.3.total_cmp(&b.3))
            .map(|(i, rate, least, _)| (i, rate, least))
    }

    /// A segment whose estimated completion is far behind what a typical connection of this
    /// download would need: more than 3 s left (1 s for a rest too small to split) and at least
    /// 4× slower than typical.
    fn race_candidate(g: &Inner) -> Option<usize> {
        let mut peaks: Vec<u64> = g
            .segs
            .iter()
            .map(|s| s.peak_rate)
            .filter(|r| *r > 0)
            .collect();
        if peaks.is_empty() {
            return None;
        }
        peaks.sort_unstable();
        let typical = peaks[peaks.len() / 2];
        g.segs
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                s.owner.is_some() && s.racer.is_none() && !s.done() && s.end != UNKNOWN_END
            })
            .filter(|(_, s)| {
                let own = eta_secs(s.remaining(), s.rate());
                // A rest too small to split costs next to nothing to fetch twice.
                let patience = if s.remaining() < 2 * MIN_TAIL {
                    SLOW_TAIL_SECS
                } else {
                    3.0
                };
                own > patience && own > 4.0 * eta_secs(s.remaining(), typical)
            })
            .max_by(|(_, a), (_, b)| {
                eta_secs(a.remaining(), a.rate()).total_cmp(&eta_secs(b.remaining(), b.rate()))
            })
            .map(|(i, _)| i)
    }

    /// Records the end of the worker's current (bounded) request — the split hint.
    pub(crate) fn set_request_end(&self, seg: usize, worker: WorkerId, req_end: u64) {
        let mut g = self.lock();
        let s = &mut g.segs[seg];
        if s.owner == Some(worker) {
            s.req_end = req_end;
        }
    }

    /// Current end of a segment (may have shrunk because of a split).
    pub(crate) fn end_of(&self, seg: usize) -> u64 {
        self.lock().segs[seg].end
    }

    /// Accounts `n` received bytes that start at `cursor` for `worker`.
    pub(crate) fn advance(&self, seg: usize, worker: WorkerId, cursor: u64, n: u64) -> Advance {
        let mut g = self.lock();
        let s = &mut g.segs[seg];
        let participant = s.owner == Some(worker) || s.racer == Some(worker);
        if !participant || s.done() || cursor >= s.end {
            return Advance {
                accept: 0,
                progressed: 0,
                stop: true,
            };
        }
        let accept = n.min(s.end - cursor);
        let new = cursor + accept;
        let progressed = new.saturating_sub(s.pos);
        if progressed > 0 {
            s.pos = new;
            s.received += progressed;
        }
        let done = s.done();
        if done {
            s.owner = None;
            s.racer = None;
            s.retrying = false;
        }
        let stop = done || new >= s.end;
        drop(g);
        if progressed > 0 {
            self.downloaded.fetch_add(progressed, Ordering::Relaxed);
        }
        Advance {
            accept,
            progressed,
            stop,
        }
    }

    /// Marks the end of an unknown-size stream: the segment ends at its frontier.
    pub(crate) fn complete_unknown(&self, seg: usize) -> u64 {
        let mut g = self.lock();
        let s = &mut g.segs[seg];
        s.end = s.pos;
        s.owner = None;
        let size = s.pos;
        g.total = Some(size);
        size
    }

    /// Resets a single-stream (non-resumable) download to zero before restarting it. The
    /// caller must have flushed the writer first.
    pub(crate) fn reset_single(&self) {
        let mut g = self.lock();
        for s in g.segs.iter_mut() {
            s.pos = s.start;
            s.written = s.start;
            s.extra = None;
        }
        drop(g);
        self.downloaded.store(0, Ordering::Relaxed);
    }

    /// Gives an assignment back (error, pause, retirement). A racer is promoted to owner.
    pub(crate) fn release(&self, seg: usize, worker: WorkerId, failed: bool) {
        let mut g = self.lock();
        let s = &mut g.segs[seg];
        if s.owner == Some(worker) {
            s.owner = s.racer.take();
            s.req_end = 0;
            s.retrying = false;
            s.failed = failed && s.owner.is_none() && !s.done();
        } else if s.racer == Some(worker) {
            s.racer = None;
        }
        if g.watched.gives_way == Some(worker) {
            g.watched.gives_way = None;
        }
    }

    /// Flags a segment as waiting for a retry (for snapshots).
    pub(crate) fn set_retrying(&self, seg: usize, retrying: bool) {
        self.lock().segs[seg].retrying = retrying;
    }

    /// Called by the writer after `[offset, offset + len)` of `seg` was written to the OS.
    pub(crate) fn on_flushed(&self, seg: usize, offset: u64, len: u64) {
        let mut g = self.lock();
        let s = &mut g.segs[seg];
        let end = offset + len;
        if offset <= s.written {
            s.written = s.written.max(end);
        } else {
            // Not contiguous yet (race partner ahead): remember it, merging overlaps.
            s.extra = match s.extra {
                Some((a, b)) if offset <= b && end >= a => Some((a.min(offset), b.max(end))),
                Some((a, b)) if a < offset => Some((a, b)), // keep the lower one
                _ => Some((offset, end)),
            };
        }
        if let Some((a, b)) = s.extra
            && a <= s.written
        {
            s.written = s.written.max(b);
            s.extra = None;
        }
        // Never claim beyond the (possibly shrunk) segment end.
        s.written = s.written.min(s.end.max(s.start));
        drop(g);
        if self.written.receiver_count() > 0 {
            self.written.send_modify(|n| *n = n.wrapping_add(1));
        }
    }

    /// Durable segment states (`pos` = written frontier), sorted by start.
    pub(crate) fn durable_states(&self) -> Vec<SegmentState> {
        let g = self.lock();
        let mut v: Vec<SegmentState> = g
            .segs
            .iter()
            .map(|s| SegmentState {
                start: s.start,
                pos: s.written.min(s.end).max(s.start),
                end: s.end,
            })
            .collect();
        v.sort_by_key(|s| s.start);
        v
    }

    /// Updates speed meters; call periodically.
    pub(crate) fn tick(&self, now: Instant) {
        let mut g = self.lock();
        g.hold.look(now, self.downloaded());
        let Inner { segs, hold, .. } = &mut *g;
        let held = self.held.load(Ordering::Relaxed);
        for s in segs.iter_mut() {
            // One that holds back hasn't stopped, and is as fast as before.
            if held && s.owner.is_some() && hold.holds(now, span_of(s.pos)) {
                s.meter.rest(s.received, now);
                s.last_growth = Some((s.received, now));
                continue;
            }
            let r = s.meter.update(s.received, now);
            s.peak_rate = s.peak_rate.max(r);
            match s.last_growth {
                Some((received, since)) if received == s.received => {
                    s.stalled = now.saturating_duration_since(since) >= STALLED;
                }
                _ => {
                    s.last_growth = Some((s.received, now));
                    s.stalled = false;
                }
            }
        }
    }

    /// Snapshot views, sorted by start.
    pub(crate) fn views(&self) -> Vec<SegmentView> {
        let g = self.lock();
        let mut v: Vec<SegmentView> = g
            .segs
            .iter()
            .map(|s| SegmentView {
                start: s.start,
                pos: s.pos,
                end: s.end,
                speed: if s.done() { 0 } else { s.meter.rate() },
                status: if s.done() {
                    SegmentStatus::Done
                } else if s.retrying {
                    SegmentStatus::Retrying
                } else if s.owner.is_some() {
                    SegmentStatus::Active
                } else if s.failed {
                    SegmentStatus::Failed
                } else {
                    SegmentStatus::Idle
                },
            })
            .collect();
        v.sort_by_key(|s| s.start);
        v
    }

    #[cfg(test)]
    pub(crate) fn set_rate_for_test(&self, seg: usize, rate: u64, peak: u64) {
        let mut g = self.lock();
        let s = &mut g.segs[seg];
        // Feed the meter twice so `rate()` reflects the given value.
        let t0 = Instant::now();
        s.meter.reset(0, t0);
        s.meter.update(rate, t0 + std::time::Duration::from_secs(1));
        s.peak_rate = peak;
    }
}

// Proofs for Kani (`cargo kani -p prism-engine`). Each harness starts from any valid table and
// applies one operation: an invariant every operation keeps holds after any number of them, so
// this covers whole downloads without simulating them.
#[cfg(kani)]
mod proofs {
    use super::*;

    const WORKERS: WorkerId = 2;
    /// Segments of the starting table; a split adds one.
    const SEGS: usize = 3;
    /// `acquire` scans the table and splits: it is checked on a smaller table to stay within
    /// a laptop's memory. The split itself only depends on the segment it cuts.
    const ACQUIRE_SEGS: usize = 1;

    /// One byte of the file chosen by Kani, and whether the writer has written it. What holds
    /// for an arbitrary byte holds for all of them.
    struct Probe {
        x: u64,
        written: bool,
    }

    impl Probe {
        fn within(&self, from: u64, to: u64) -> bool {
            from <= self.x && self.x < to
        }
    }

    /// Any table of `K` segments in a valid state, with a probe consistent with it: the
    /// segments partition `[0, total)`, `start <= written <= pos <= end`, a range flushed
    /// ahead of `written` lies within `(written, pos]`, a finished segment has no worker, an
    /// owner never races itself, and every byte below `written` or in that range was written.
    fn any_valid_table<const K: usize>() -> (SegmentTable, u64, Probe) {
        let total: u64 = kani::any_where(|t: &u64| *t > 0);
        let probe = Probe {
            x: kani::any(),
            written: kani::any(),
        };
        let mut segs = Vec::with_capacity(K + 1);
        let mut start = 0;
        let mut downloaded = 0;
        for i in 0..K {
            let end = if i + 1 == K {
                total
            } else {
                kani::any_where(|e: &u64| *e > start && *e < total)
            };
            let pos = kani::any_where(|p: &u64| *p >= start && *p <= end);
            let mut seg = Seg::new(start, pos, end);
            seg.written = kani::any_where(|w: &u64| *w >= start && *w <= pos);
            if kani::any() {
                let a = kani::any_where(|a: &u64| *a > seg.written && *a < pos);
                let b = kani::any_where(|b: &u64| *b > a && *b <= pos);
                seg.extra = Some((a, b));
                kani::assume(!probe.within(a, b) || probe.written);
            }
            kani::assume(!probe.within(start, seg.written) || probe.written);
            if !seg.done() && kani::any() {
                let owner = kani::any_where(|w: &WorkerId| *w < WORKERS);
                seg.owner = Some(owner);
                if kani::any() {
                    seg.racer = Some(kani::any_where(|w: &WorkerId| *w < WORKERS && *w != owner));
                }
            }
            // 0, or the end of the owner's request: within the segment when it was set, so at
            // most the file size even once a split has shrunk the segment.
            if kani::any() {
                seg.req_end = kani::any_where(|r: &u64| *r > start && *r <= total);
            }
            downloaded += pos - start;
            segs.push(seg);
            start = end;
        }
        let table = SegmentTable {
            inner: Mutex::new(Inner {
                segs,
                total: Some(total),
                min_split: SPLIT_ALIGN,
                splittable: true,
                watched: Watched::default(),
                hold: Hold::default(),
            }),
            downloaded: AtomicU64::new(downloaded),
            watched_at: AtomicU64::new(u64::MAX),
            held: AtomicBool::new(false),
            written: Default::default(),
        };
        (table, total, probe)
    }

    /// The invariants of `any_valid_table`, plus the progress counter matching the frontiers.
    fn assert_valid(t: &SegmentTable, total: u64, probe: &Probe) {
        let g = t.lock();
        let mut covered = 0u64;
        let mut received = 0u64;
        for (i, s) in g.segs.iter().enumerate() {
            assert!(s.start <= s.written && s.written <= s.pos && s.pos <= s.end);
            assert!(s.end <= total);
            if let Some((a, b)) = s.extra {
                assert!(s.written < a && a < b && b <= s.pos);
                assert!(!probe.within(a, b) || probe.written);
            }
            assert!(
                !probe.within(s.start, s.written) || probe.written,
                "durable frontier covers an unwritten byte"
            );
            assert!(!s.done() || (s.owner.is_none() && s.racer.is_none()));
            assert!(s.racer.is_none() || s.racer != s.owner);
            for o in &g.segs[i + 1..] {
                assert!(s.end <= o.start || o.end <= s.start, "segments overlap");
            }
            covered += s.end - s.start;
            received += s.pos - s.start;
        }
        assert_eq!(covered, total, "segments leave a gap");
        assert_eq!(received, t.downloaded.load(Ordering::Relaxed));
    }

    /// A worker with no assignment in the table.
    fn idle_worker(t: &SegmentTable) -> WorkerId {
        let w = kani::any_where(|w: &WorkerId| *w < WORKERS);
        let g = t.lock();
        kani::assume(
            g.segs
                .iter()
                .all(|s| s.owner != Some(w) && s.racer != Some(w)),
        );
        w
    }

    /// A segment and one of the workers on it.
    fn busy_worker(t: &SegmentTable) -> (usize, WorkerId) {
        let g = t.lock();
        let seg = kani::any_where(|i: &usize| *i < g.segs.len());
        let w = kani::any_where(|w: &WorkerId| *w < WORKERS);
        kani::assume(g.segs[seg].owner == Some(w) || g.segs[seg].racer == Some(w));
        (seg, w)
    }

    /// Taking unowned work or splitting a segment.
    #[kani::proof]
    #[kani::unwind(5)]
    fn acquire_keeps_the_invariants() {
        let (t, total, probe) = any_valid_table::<ACQUIRE_SEGS>();
        let w = idle_worker(&t);
        let got = t.acquire(w, false);
        kani::cover!(
            matches!(got, Some((_, AcquireKind::Split { .. }))),
            "a segment is split"
        );
        assert_valid(&t, total, &probe);
    }

    /// A chunk received at the worker's cursor, which is never past the frontier.
    #[kani::proof]
    #[kani::unwind(5)]
    fn advance_keeps_the_invariants() {
        let (t, total, probe) = any_valid_table::<SEGS>();
        let (seg, w) = busy_worker(&t);
        let (start, pos, _) = t.bounds(seg);
        let cursor = kani::any_where(|c: &u64| *c >= start && *c <= pos);
        let adv = t.advance(seg, w, cursor, kani::any_where(|n: &u64| *n > 0));
        kani::cover!(
            adv.progressed > 0 && t.lock().segs[seg].done(),
            "a segment finishes"
        );
        assert_valid(&t, total, &probe);
    }

    /// The writer reporting a chunk it wrote: any chunk accepted for the segment, in any order.
    #[kani::proof]
    #[kani::unwind(5)]
    fn flush_keeps_the_invariants() {
        let (t, total, mut probe) = any_valid_table::<SEGS>();
        let seg = kani::any_where(|i: &usize| *i < SEGS);
        let (start, pos, _) = t.bounds(seg);
        let offset = kani::any_where(|o: &u64| *o >= start && *o < pos);
        let len = kani::any_where(|l: &u64| *l > 0 && *l <= pos - offset);
        probe.written |= probe.within(offset, offset + len);
        let before = t.lock().segs[seg].extra;
        t.on_flushed(seg, offset, len);
        let after = t.lock().segs[seg].extra;
        kani::cover!(
            before.is_none() && after.is_some(),
            "a chunk written ahead waits"
        );
        kani::cover!(
            before.is_some() && after.is_none(),
            "a waiting chunk is merged"
        );
        assert_valid(&t, total, &probe);
    }

    /// A worker giving its assignment back; a racer takes over.
    #[kani::proof]
    #[kani::unwind(5)]
    fn release_keeps_the_invariants() {
        let (t, total, probe) = any_valid_table::<SEGS>();
        let (seg, w) = busy_worker(&t);
        t.release(seg, w, kani::any());
        assert_valid(&t, total, &probe);
    }

    /// The checkpoint a resume starts from never claims a byte the writer has not written.
    #[kani::proof]
    #[kani::unwind(5)]
    fn resume_starts_from_written_bytes() {
        let (t, total, probe) = any_valid_table::<SEGS>();
        let resumed = SegmentTable::from_states(&t.durable_states(), total, SPLIT_ALIGN);
        assert_valid(&resumed, total, &probe);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1 << 20;

    fn check_partition(t: &SegmentTable, total: u64) {
        let states = t.durable_states();
        let mut expect = 0;
        for s in &states {
            assert_eq!(s.start, expect, "gap/overlap in {states:?}");
            assert!(s.start <= s.pos && s.pos <= s.end);
            expect = s.end;
        }
        assert_eq!(expect, total);
    }

    #[test]
    fn align_up_saturates_at_the_top() {
        assert_eq!(align_up(0), 0);
        assert_eq!(align_up(5000), 2 * SPLIT_ALIGN);
        assert_eq!(align_up(u64::MAX - 1), u64::MAX);
        assert_eq!(align_up(u64::MAX), u64::MAX);
    }

    #[test]
    fn splitting_invariants() {
        let total = 100 * MIB + 12345;
        let t = SegmentTable::new(Some(total), MIB, true);
        let (a0, k0) = t.acquire(0, false).unwrap();
        assert_eq!(k0, AcquireKind::Unowned);
        assert_eq!(a0.cursor, 0);
        // 31 more workers steal.
        for w in 1..32 {
            let (a, k) = t.acquire(w, false).unwrap();
            match k {
                AcquireKind::Split { at, end } => {
                    assert_eq!(at % SPLIT_ALIGN, 0, "aligned split");
                    assert!(end - at >= MIB, "min split respected");
                    assert_eq!(a.cursor, at);
                }
                other => panic!("expected split, got {other:?}"),
            }
            check_partition(&t, total);
        }
        // Every piece is still >= min split.
        for s in t.durable_states() {
            assert!(s.end - s.start >= MIB);
        }
    }

    /// Plays a made-up download of 64 connections' worth of steps and writes down who got what.
    fn a_long_story() -> String {
        let total = 300 * MIB + 777;
        let t = SegmentTable::new(Some(total), MIB, true);
        let mut at: Vec<Option<(usize, u64)>> = vec![None; 9];
        let mut dice = 12345u64;
        let mut roll = |n: u64| {
            dice = dice
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (dice >> 33) % n
        };
        let mut story = String::new();
        for step in 0..4000 {
            let w = roll(9) as usize;
            match at[w] {
                None => {
                    if let Some((a, kind)) = t.acquire_at(w as u32, roll(5) * MIB, step % 3 == 0) {
                        story += &format!("{w} {} {} {kind:?}\n", a.seg, a.cursor);
                        at[w] = Some((a.seg, a.cursor));
                        let rate = (roll(40) + 1) * 100_000;
                        t.set_rate_for_test(a.seg, rate, rate);
                    }
                }
                Some((seg, cursor)) => {
                    let n = roll(400_000) + 1;
                    let got = t.advance(seg, w as u32, cursor, n);
                    if got.accept > 0 {
                        t.on_flushed(seg, cursor, got.accept);
                    }
                    at[w] = (!got.stop).then_some((seg, cursor + got.accept));
                    if at[w].is_some() && roll(60) == 0 {
                        t.release(seg, w as u32, roll(2) == 0);
                        at[w] = None;
                    }
                }
            }
        }
        check_partition(&t, total);
        story
    }

    #[test]
    fn nobody_watches_nothing_changes() {
        let story = a_long_story();
        let sum = story.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
        });
        assert_eq!(
            (story.lines().count(), sum),
            (53, 17719756730600945246),
            "{}",
            &story[..400]
        );
    }

    /// Eight connections, each a while into its part, at these speeds.
    fn eight_at_work(rates: [u64; 8]) -> SegmentTable {
        let t = SegmentTable::new(Some(800 * MIB), MIB, true);
        for w in 0..8 {
            t.acquire(w, false).unwrap();
        }
        for (w, rate) in rates.into_iter().enumerate() {
            let (start, ..) = t.bounds(w);
            t.advance(w, w as u32, start, MIB);
            t.on_flushed(w, start, MIB);
            t.set_rate_for_test(w, rate, rate);
        }
        t
    }

    fn who_gives_way(t: &SegmentTable) -> Vec<u32> {
        (0..8).filter(|w| t.gives_way(*w)).collect()
    }

    #[test]
    fn the_watched_place_is_taken_first() {
        let t = eight_at_work([MIB; 8]);
        let place = 333 * MIB + 70_001;
        t.watch(Some(place), false);
        let [w] = who_gives_way(&t)[..] else { panic!() };
        let seg = (0..8).find(|s| *s == w as usize).unwrap();
        t.release(seg, w, false);
        let (a, _) = t.acquire_at(w, MIB, true).unwrap();
        assert_eq!(a.cursor, align_down(place));
        check_partition(&t, 800 * MIB);
        // It is on its way now: nobody else has to stop.
        assert!(who_gives_way(&t).is_empty());
        t.watch(Some(place + 1000), false);
        assert!(who_gives_way(&t).is_empty());
        // Without a watcher everything is as always.
        t.watch(None, false);
        assert!(who_gives_way(&t).is_empty());
    }

    #[test]
    fn one_connection_gives_way() {
        // The third is the slowest, so its part would be done last.
        let t = eight_at_work([MIB, MIB, MIB / 8, MIB, MIB, MIB, MIB, MIB]);
        let (_, pos, _) = t.bounds(5);
        // Just ahead of a connection: it gets there by itself.
        t.watch(Some(pos + 300 * 1024), false);
        assert!(who_gives_way(&t).is_empty());
        // Far ahead of it: somebody has to go there.
        t.watch(Some(pos + 20 * MIB), false);
        assert_eq!(who_gives_way(&t), [2]);
        // What is there already is skipped.
        let (start, ..) = t.bounds(4);
        t.watch(Some(start + 5), false);
        assert!(who_gives_way(&t).is_empty());
    }

    #[test]
    fn only_the_last_place_counts() {
        let t = eight_at_work([MIB; 8]);
        for i in 0..50 {
            t.watch(Some((i * 97 % 700) * MIB + 40 * MIB), false);
            assert!(who_gives_way(&t).len() <= 1);
        }
        t.watch(Some(555 * MIB), false);
        let [w] = who_gives_way(&t)[..] else { panic!() };
        t.release(w as usize, w, false);
        assert_eq!(t.acquire_at(w, MIB, true).unwrap().0.cursor, 555 * MIB);
    }

    #[test]
    fn who_holds_back_hasnt_stopped() {
        let t = eight_at_work([MIB; 8]);
        let begun = Instant::now();
        let at = |ms: u64| begun + Duration::from_millis(ms);
        // The line gives the same, however many share it: 8 MiB a second.
        let run = |from: u64, to: u64, who: &[usize]| {
            for ms in (from..to).step_by(250) {
                for w in who.iter().cycle().take(8) {
                    let (_, pos, _) = t.bounds(*w);
                    t.advance(*w, *w as u32, pos, MIB / 4);
                }
                t.tick(at(ms));
            }
        };
        run(0, 3000, &[0, 1, 2, 3, 4, 5, 6, 7]);
        assert!(!t.holds(300 * MIB), "nobody waits");
        // Somebody waits where the first one is; the others say nothing for two seconds.
        t.held.store(true, Ordering::Relaxed);
        for from in [3000, 3500, 4000, 4500] {
            let here = t.bounds(0).1 as f64;
            t.lock().hold.ask(at(from), (here - 1.0, here + 9e6));
            run(from, from + 500, &[0]);
        }
        let g = t.lock();
        assert!(g.segs.iter().all(|s| !s.stalled), "{:?}", g.segs);
        assert!(
            g.segs.iter().all(|s| s.meter.rate() > MIB / 2),
            "{:?}",
            g.segs
        );
    }

    #[test]
    fn whoever_is_on_the_way_is_not_held() {
        let t = eight_at_work([MIB; 8]);
        let (_, pos, _) = t.bounds(3);
        // Fast enough to be there soon, though it is more than half a megabyte away.
        t.set_rate_for_test(3, 3 * MIB, 3 * MIB);
        let place = pos + 2 * MIB;
        t.watch(Some(place), false);
        assert!(who_gives_way(&t).is_empty());
        t.lock().hold.set_usual(1e6);
        assert!(t.waits(Some(place)));
        assert!(!t.holds(pos) && !t.holds(place) && t.holds(t.bounds(5).1));
        // Far from it, the one that gives way leaves its work and starts there.
        t.set_rate_for_test(3, MIB, MIB);
        t.watch(Some(place + 9 * MIB), false);
        assert_eq!(who_gives_way(&t).len(), 1);
        assert!(t.waits(Some(place + 9 * MIB)));
        assert!(t.holds(pos) && !t.holds(place + 9 * MIB));
    }

    #[test]
    fn a_hungry_watcher_gets_help_near_the_place() {
        let t = eight_at_work([200 * 1024; 8]);
        let place = 420 * MIB;
        t.watch(Some(place), false);
        for round in 0..4 {
            let [w] = who_gives_way(&t)[..] else {
                panic!("round {round}")
            };
            let seg = t.seg_of(w).unwrap();
            t.release(seg, w, false);
            let (a, _) = t.acquire_at(w, 200 * 1024, true).unwrap();
            assert!(
                (place..place + AHEAD).contains(&a.cursor),
                "{round}: {}",
                a.cursor
            );
            check_partition(&t, 800 * MIB);
            t.watch(Some(place), true);
        }
    }

    #[test]
    fn those_that_stand_still_are_not_asked() {
        let t = eight_at_work([MIB; 8]);
        let now = Instant::now();
        t.tick(now);
        t.tick(now + STALLED);
        t.watch(Some(777 * MIB), false);
        assert!(who_gives_way(&t).is_empty());
    }

    #[test]
    fn a_connection_that_stands_still_at_the_place_is_raced() {
        let t = eight_at_work([MIB; 8]);
        // The third stands still from here on; the reader has all it brought.
        let now = Instant::now();
        t.tick(now);
        for w in [0, 1, 3, 4, 5, 6, 7] {
            let seg = t.seg_of(w).unwrap();
            let at = t.bounds(seg).1;
            t.advance(seg, w, at, 64 * 1024);
        }
        t.tick(now + STALLED);
        let still = t.seg_of(2).unwrap();
        let (_, at, end) = t.bounds(still);
        t.watch(Some(at), false);
        let [w] = who_gives_way(&t)[..] else {
            panic!("nobody comes to help")
        };
        assert_ne!(w, 2);
        t.release(t.seg_of(w).unwrap(), w, false);
        let (a, kind) = t.acquire_at(w, MIB, false).unwrap();
        assert_eq!((a.seg, a.cursor, a.race), (still, at, true));
        assert_eq!(kind, AcquireKind::Race { end });
        // One at that place is enough: nobody else is sent away for it, and what the others
        // are told to do from now on they can do.
        t.watch(Some(at), false);
        assert!(who_gives_way(&t).is_empty());
        for _ in 0..12 {
            t.watch(Some(at), true);
            let Some(&w) = who_gives_way(&t).first() else {
                break;
            };
            t.release(t.seg_of(w).unwrap(), w, false);
            let (a, _) = t.acquire_at(w, MIB, true).unwrap();
            assert!((at..at + AHEAD).contains(&a.cursor), "{}", a.cursor);
        }
        check_partition(&t, 800 * MIB);
    }

    #[test]
    fn somebody_else_is_asked_when_one_does_not_obey() {
        let t = eight_at_work([MIB; 8]);
        t.watch(Some(420 * MIB), false);
        let [first] = who_gives_way(&t)[..] else {
            panic!("nobody is asked")
        };
        // Its server refuses it, or it waits for a retry.
        t.set_retrying(t.seg_of(first).unwrap(), true);
        t.watch(Some(420 * MIB), false);
        let [second] = who_gives_way(&t)[..] else {
            panic!("nobody else is asked")
        };
        assert_ne!(first, second);
        // Or it ends without taking new work.
        t.release(t.seg_of(second).unwrap(), second, false);
        assert!(!t.gives_way(second));
        t.watch(Some(420 * MIB), false);
        assert_eq!(who_gives_way(&t).len(), 1);
    }

    #[test]
    fn one_that_never_worked_is_asked_last() {
        let t = eight_at_work([MIB, MIB, MIB, 0, MIB, MIB, MIB, MIB]);
        t.watch(Some(777 * MIB), false);
        assert!(!t.gives_way(3) && who_gives_way(&t).len() == 1);
    }

    #[test]
    fn one_stream_cannot_jump() {
        let t = SegmentTable::new(Some(100 * MIB), MIB, false);
        let (a, _) = t.acquire(0, false).unwrap();
        t.watch(Some(50 * MIB), true);
        assert!(!t.gives_way(0));
        t.release(a.seg, 0, false);
        assert_eq!(t.acquire(0, false).unwrap().0.cursor, 0);
    }

    #[test]
    fn what_is_written_is_known() {
        let t = SegmentTable::new(Some(10 * MIB), MIB, true);
        let (a, _) = t.acquire(0, false).unwrap();
        let (b, _) = t.acquire(1, false).unwrap();
        assert_eq!((a.cursor, b.cursor), (0, 5 * MIB));
        t.advance(a.seg, 0, 0, 2 * MIB);
        assert_eq!(t.written_from(0), 0, "received isn't written");
        t.on_flushed(a.seg, 0, MIB);
        t.advance(b.seg, 1, 5 * MIB, MIB);
        t.on_flushed(b.seg, 5 * MIB, MIB);
        assert_eq!((t.written_from(0), t.written_from(1000)), (MIB, MIB - 1000));
        assert_eq!((t.written_from(MIB), t.written_from(10 * MIB)), (0, 0));
        assert_eq!(t.written_ranges(), [0..MIB, 5 * MIB..6 * MIB]);
        // Across two parts.
        t.advance(a.seg, 0, 2 * MIB, 3 * MIB);
        t.on_flushed(a.seg, MIB, 4 * MIB);
        assert_eq!(t.written_from(10), 6 * MIB - 10);
        let whole = 0..6 * MIB;
        assert_eq!(t.written_ranges(), [whole]);
    }

    #[test]
    fn no_split_below_twice_min() {
        let t = SegmentTable::new(Some(2 * MIB - 1), MIB, true);
        t.acquire(0, false).unwrap();
        assert!(t.acquire(1, false).is_none());
        assert!(!t.has_work(false));
        let t = SegmentTable::new(Some(2 * MIB), MIB, true);
        t.acquire(0, false).unwrap();
        assert!(t.has_work(false));
        let (_, k) = t.acquire(1, false).unwrap();
        assert_eq!(
            k,
            AcquireKind::Split {
                at: MIB,
                end: 2 * MIB
            }
        );
    }

    #[test]
    fn split_respects_in_flight_request() {
        let t = SegmentTable::new(Some(64 * MIB), MIB, true);
        let (a, _) = t.acquire(0, false).unwrap();
        // Victim requested the first 40 MiB: split behind it.
        t.set_request_end(a.seg, 0, 40 * MIB);
        let (_, k) = t.acquire(1, false).unwrap();
        assert_eq!(
            k,
            AcquireKind::Split {
                at: 40 * MIB,
                end: 64 * MIB
            }
        );
        // Request reaching (almost) the end: fall back to the midpoint.
        let t = SegmentTable::new(Some(64 * MIB), MIB, true);
        t.acquire(0, false).unwrap();
        t.set_request_end(0, 0, 64 * MIB - 4096);
        let (_, k) = t.acquire(1, false).unwrap();
        assert_eq!(
            k,
            AcquireKind::Split {
                at: 32 * MIB,
                end: 64 * MIB
            }
        );
    }

    #[test]
    fn advance_truncates_at_shrunk_end_and_counts_progress() {
        let t = SegmentTable::new(Some(8 * MIB), MIB, true);
        let (a, _) = t.acquire(0, false).unwrap();
        let adv = t.advance(a.seg, 0, 0, 1000);
        assert_eq!(
            adv,
            Advance {
                accept: 1000,
                progressed: 1000,
                stop: false
            }
        );
        let (b, k) = t.acquire(1, false).unwrap();
        let AcquireKind::Split { at, .. } = k else {
            panic!()
        };
        // Victim receives a chunk crossing the new end.
        let adv = t.advance(a.seg, 0, at - 10, 100);
        assert_eq!(adv.accept, 10);
        assert!(adv.stop);
        // Thief completes its piece.
        let adv = t.advance(b.seg, 1, at, 8 * MIB - at);
        assert!(adv.stop);
        assert_eq!(t.downloaded(), 1000 + (at - 1000) + (8 * MIB - at));
        assert!(t.all_done());
        check_partition(&t, 8 * MIB);
    }

    #[test]
    fn unowned_segments_are_taken_first_and_release_works() {
        let t = SegmentTable::new(Some(16 * MIB), MIB, true);
        let (a, _) = t.acquire(0, false).unwrap();
        t.advance(a.seg, 0, 0, MIB);
        t.release(a.seg, 0, true);
        assert_eq!(t.views()[0].status, SegmentStatus::Failed);
        let (b, k) = t.acquire(7, false).unwrap();
        assert_eq!(k, AcquireKind::Unowned);
        assert_eq!(b.cursor, MIB);
        // Non-owner cannot advance.
        assert!(t.advance(b.seg, 0, MIB, 10).stop);
    }

    #[test]
    fn race_on_slow_tail() {
        let t = SegmentTable::new(Some(3 * MIB / 2), MIB, true);
        let (a, _) = t.acquire(0, false).unwrap();
        t.advance(a.seg, 0, 0, 100 * 1024);
        // Not splittable (< 2 MiB). Fast typical peak, slow current rate.
        t.set_rate_for_test(a.seg, 10 * 1024, 10 * MIB);
        assert!(t.acquire(1, false).is_none());
        let (r, k) = t.acquire(1, true).unwrap();
        assert!(r.race);
        assert!(matches!(k, AcquireKind::Race { .. }));
        assert_eq!(r.cursor, 100 * 1024);
        // Racer runs ahead and finishes; owner's next chunk is told to stop.
        let rest = 3 * MIB / 2 - r.cursor;
        let adv = t.advance(r.seg, 1, r.cursor, rest);
        assert_eq!(adv.accept, rest);
        assert!(adv.stop);
        assert!(t.all_done());
        let adv = t.advance(a.seg, 0, 100 * 1024, 4096);
        assert_eq!(
            adv,
            Advance {
                accept: 0,
                progressed: 0,
                stop: true
            }
        );
        assert_eq!(t.downloaded(), 3 * MIB / 2);
    }

    #[test]
    fn race_participant_behind_does_not_double_count() {
        let t = SegmentTable::new(Some(MIB), MIB, true);
        let (a, _) = t.acquire(0, false).unwrap();
        t.advance(a.seg, 0, 0, 200_000);
        t.set_rate_for_test(a.seg, 1000, 10 * MIB);
        let (r, _) = t.acquire(1, true).unwrap();
        // Owner continues ahead of the racer.
        t.advance(a.seg, 0, 200_000, 100_000);
        let adv = t.advance(r.seg, 1, r.cursor, 50_000);
        assert_eq!(adv.accept, 50_000);
        assert_eq!(adv.progressed, 0);
        assert_eq!(t.downloaded(), 300_000);
        // Owner fails: racer is promoted and keeps going.
        t.release(a.seg, 0, true);
        let adv = t.advance(r.seg, 1, 250_000, 100_000);
        assert_eq!(adv.progressed, 50_000);
        assert_eq!(t.downloaded(), 350_000);
    }

    #[test]
    fn flush_accounting_and_durable_states() {
        let t = SegmentTable::new(Some(4 * MIB), MIB, true);
        let (a, _) = t.acquire(0, false).unwrap();
        t.advance(a.seg, 0, 0, 300);
        t.on_flushed(a.seg, 0, 100);
        assert_eq!(t.durable_states()[0].pos, 100);
        // Out-of-order flush beyond the frontier is held back...
        t.on_flushed(a.seg, 200, 100);
        assert_eq!(t.durable_states()[0].pos, 100);
        // ...and merged once the gap is filled.
        t.on_flushed(a.seg, 100, 100);
        assert_eq!(t.durable_states()[0].pos, 300);
        assert_eq!(t.durable_states()[0].end, 4 * MIB);
    }

    #[test]
    fn unknown_size_single_stream() {
        let t = SegmentTable::new(None, MIB, true);
        assert!(t.remaining().is_none());
        let (a, _) = t.acquire(0, true).unwrap();
        assert!(
            t.acquire(1, true).is_none(),
            "unknown size is never split or raced"
        );
        let adv = t.advance(a.seg, 0, 0, 5000);
        assert!(!adv.stop);
        assert_eq!(t.complete_unknown(a.seg), 5000);
        assert_eq!(t.total(), Some(5000));
        assert!(t.all_done());
        t.reset_single();
        assert_eq!(t.downloaded(), 0);
    }

    #[test]
    fn resume_from_states() {
        let states = vec![
            SegmentState {
                start: 0,
                pos: MIB,
                end: MIB,
            },
            SegmentState {
                start: MIB,
                pos: MIB + 10,
                end: 3 * MIB,
            },
        ];
        let t = SegmentTable::from_states(&states, 3 * MIB, MIB);
        assert_eq!(t.downloaded(), MIB + 10);
        assert_eq!(t.first_pending(), Some(1));
        let a = t.claim(1, 0).unwrap();
        assert_eq!(a.cursor, MIB + 10);
        assert!(t.claim(1, 2).is_none());
        assert_eq!(t.durable_states(), states);
    }

    /// Downloads `total` bytes in simulated time over connections of fixed `rates` (bytes/s)
    /// and returns the seconds it took.
    /// `frozen`: this worker's connection stops delivering after so many seconds.
    fn simulate(total: u64, rates: &[u64], frozen: Option<(usize, f64)>) -> f64 {
        const DT: f64 = 0.05;
        let t = SegmentTable::new(Some(total), MIB, true);
        let t0 = Instant::now();
        // (assignment, cursor, end of the current request)
        let mut work: Vec<Option<(Assignment, u64, u64)>> = vec![None; rates.len()];
        let mut known = vec![0u64; rates.len()];
        for step in 0..100_000u32 {
            if t.all_done() {
                check_partition_received(&t, total);
                return f64::from(step) * DT;
            }
            if step % 5 == 0 {
                t.tick(t0 + std::time::Duration::from_secs_f64(f64::from(step) * DT));
            }
            for (w, rate) in rates.iter().enumerate() {
                let id = w as WorkerId;
                if work[w].is_none() {
                    work[w] = t
                        .acquire_at(id, known[w], true)
                        .map(|(a, _)| (a, a.cursor, 0));
                }
                let Some((a, cursor, req_end)) = work[w].as_mut() else {
                    continue;
                };
                if *cursor >= *req_end {
                    *req_end = t.end_of(a.seg).min(*cursor + (4 * MIB).max(2 * rate));
                    if !a.race {
                        t.set_request_end(a.seg, id, *req_end);
                    }
                }
                let stuck = frozen.is_some_and(|(f, at)| f == w && f64::from(step) * DT >= at);
                let n = if stuck { 0 } else { (*rate as f64 * DT) as u64 };
                let adv = t.advance(a.seg, id, *cursor, n.min(*req_end - *cursor));
                *cursor += adv.accept;
                if adv.stop {
                    known[w] = *rate;
                    work[w] = None;
                }
            }
        }
        panic!("never finished");
    }

    fn check_partition_received(t: &SegmentTable, total: u64) {
        assert_eq!(t.downloaded(), total);
        let views = t.views();
        let mut expect = 0;
        for v in &views {
            assert_eq!(v.start, expect, "gap/overlap");
            expect = v.end;
        }
        assert_eq!(expect, total);
    }

    #[test]
    fn uneven_connections_finish_together() {
        const K: u64 = 1024;
        let mix = [
            512, 512, 4096, 4096, 4096, 2048, 2048, 2048, 4096, 1024, 4096, 4096, 512, 4096, 1024,
            512,
        ];
        for (name, total, rates) in [
            ("mixed", 128 * MIB, mix.map(|r| r * K).to_vec()),
            (
                "one fast",
                64 * MIB,
                vec![8 * MIB, 256 * K, 256 * K, 256 * K],
            ),
            (
                "one slow",
                128 * MIB,
                [vec![50 * K], vec![8 * MIB; 7]].concat(),
            ),
            ("even", 128 * MIB, vec![2 * MIB; 8]),
            ("two", 40 * MIB, vec![4 * MIB, MIB]),
        ] {
            let ideal = total as f64 / rates.iter().sum::<u64>() as f64;
            let took = simulate(total, &rates, None);
            assert!(
                took <= ideal * 1.12 + 0.5,
                "{name}: {took:.2} s, ideal {ideal:.2} s"
            );
        }
    }

    #[test]
    fn equally_slow_connections_are_not_split_below_the_minimum() {
        // The line itself is slow: more connections would only fetch bytes twice.
        let t = SegmentTable::new(Some(6 * MIB), MIB, true);
        for w in 0..4 {
            t.acquire(w, true).unwrap();
        }
        for i in 0..4 {
            t.set_rate_for_test(i, 512 * 1024, 512 * 1024);
        }
        assert!(!t.has_work(true));
        assert!(t.acquire(9, true).is_none());
        // One of them far slower than the others: its rest is worth sharing.
        t.set_rate_for_test(2, 100 * 1024, 512 * 1024);
        assert!(t.has_work(true));
    }

    #[test]
    fn a_frozen_connection_does_not_hold_up_the_end() {
        // 1 s without it; noticing takes a second, fetching its rest again little.
        for at in [0.2, 0.5, 0.9] {
            let took = simulate(128 * MIB, &[8 * MIB; 16], Some((3, at)));
            assert!(took <= 2.6, "frozen at {at} s: {took:.2} s");
        }
    }
}
