//! Letting what somebody waits for go first. A film is watched while it comes: the reader stands at
//! a place, and all connections share the line with the one that fetches it. The others hold
//! their breath then, and it comes sooner by as much as they are. Where that doesn't help,
//! because the server gives each connection only so much, they go on.

use std::time::{Duration, Instant};

/// Who waits says so again and again.
const STILL: Duration = Duration::from_millis(700);
/// So long it is given to help: a new connection takes a moment, too.
const TRY: Duration = Duration::from_millis(2000);
const NOT_AGAIN: Duration = Duration::from_secs(30);

/// A connection that holds back reads a little this often: servers hang up on a silent one.
pub(crate) const BREATH: Duration = Duration::from_secs(10);

/// Places are bytes of a file, or seconds of a stream.
#[derive(Debug, Default)]
pub(crate) struct Hold {
    /// From where to where is waited for, and when somebody last said so.
    wanted: Option<((f64, f64), Instant)>,
    /// When somebody last said that they wait for another download, which this one belongs to.
    elsewhere: Option<Instant>,
    /// Since when the others hold, and what had come by then.
    since: Option<(Instant, u64)>,
    /// What comes in a second while nobody holds, and since when that is measured.
    usual: f64,
    from: Option<(Instant, u64)>,
    /// It didn't help; not before then again.
    not_before: Option<Instant>,
}

impl Hold {
    /// Somebody waits for what is from here to there. Whether the others hold for it.
    pub fn ask(&mut self, now: Instant, span: (f64, f64)) -> bool {
        self.wanted = Some((span, now));
        self.is_on(now)
    }

    #[cfg(test)]
    pub fn set_usual(&mut self, rate: f64) {
        self.usual = rate;
    }

    /// Somebody waits for the other half of the film.
    pub fn ask_for_other(&mut self, now: Instant) {
        self.elsewhere = Some(now);
    }

    fn is_on(&self, now: Instant) -> bool {
        let asked = self.wanted.is_some_and(|(_, at)| now < at + STILL);
        asked && self.usual > 0.0 && self.not_before.is_none_or(|t| now >= t)
    }

    fn is_all_held(&self, now: Instant) -> bool {
        self.elsewhere.is_some_and(|at| now < at + STILL)
    }

    /// Measures; `came`: what has come so far.
    pub fn look(&mut self, now: Instant, came: u64) {
        let rate = |(since, had): (Instant, u64)| {
            came.saturating_sub(had) as f64 / now.duration_since(since).as_secs_f64()
        };
        if self.is_on(now) {
            self.from = None;
            let since = *self.since.get_or_insert((now, came));
            if now >= since.0 + TRY && rate(since) < self.usual / 2.0 {
                self.not_before = Some(now + NOT_AGAIN);
            }
            return;
        }
        self.since = None;
        if self.is_all_held(now) {
            self.from = None;
            return;
        }
        let from = *self.from.get_or_insert((now, came));
        if now >= from.0 + Duration::from_secs(1) {
            self.usual = rate(from);
            self.from = Some((now, came));
        }
    }

    /// Whether the connection that fetches this has to wait.
    pub fn holds(&self, now: Instant, (from, to): (f64, f64)) -> bool {
        match self.wanted.filter(|_| self.is_on(now)) {
            Some((wanted, _)) => from >= wanted.1 || to <= wanted.0,
            None => {
                let own = self.wanted.is_some_and(|(_, at)| now < at + STILL);
                self.is_all_held(now) && !own
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_others_hold_as_long_as_it_helps() {
        let begun = Instant::now();
        let at = |ms: u64| begun + Duration::from_millis(ms);
        let mut h = Hold::default();
        // Nobody knows yet what the line gives.
        h.ask(at(0), (30.0, 36.0));
        h.look(at(0), 0);
        assert!(!h.holds(at(1), (60.0, 66.0)));
        h.look(at(1000), 1_000_000);
        h.ask(at(1100), (30.0, 36.0));
        h.look(at(1100), 1_100_000);
        assert!(h.holds(at(1200), (60.0, 66.0)) && h.holds(at(1200), (0.0, 30.0)));
        assert!(!h.holds(at(1200), (30.0, 36.0)), "it is what is waited for");
        assert!(!h.holds(at(1200), (33.0, 36.0)), "its sound");
        // As much comes as before: it helps.
        for ms in (1350..4000).step_by(250) {
            h.ask(at(ms), (30.0, 36.0));
            h.look(at(ms), 1000 * ms);
        }
        assert!(h.holds(at(4000), (60.0, 66.0)));
        // Nobody waits any more.
        assert!(!h.holds(at(4700), (60.0, 66.0)));
        h.look(at(4700), 4_700_000);
        h.look(at(5700), 5_700_000);
        // A server that is slow for each: much less comes now, so nobody holds for a while.
        for ms in (6000..8600).step_by(250) {
            h.ask(at(ms), (90.0, 96.0));
            h.look(at(ms), 5_700_000 + 100 * (ms - 6000));
        }
        assert!(!h.holds(at(8600), (60.0, 66.0)));
        h.ask(at(36_000), (90.0, 96.0));
        assert!(!h.holds(at(36_000), (60.0, 66.0)));
        h.ask(at(39_000), (90.0, 96.0));
        assert!(h.holds(at(39_000), (60.0, 66.0)), "it is tried again");
    }

    #[test]
    fn a_whole_download_holds_for_the_films_other_half() {
        let begun = Instant::now();
        let at = |ms: u64| begun + Duration::from_millis(ms);
        let mut h = Hold::default();
        assert!(!h.holds(at(0), (0.0, 1.0)));
        h.ask_for_other(at(0));
        assert!(h.holds(at(100), (0.0, 1.0)) && !h.holds(at(800), (0.0, 1.0)));
        // Both are waited for: neither gives way to the other.
        h.ask_for_other(at(1000));
        h.ask(at(1000), (5.0, 6.0));
        assert!(!h.holds(at(1100), (0.0, 1.0)) && !h.holds(at(1100), (5.0, 6.0)));
    }
}
