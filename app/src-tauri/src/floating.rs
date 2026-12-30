//! The floating drop: a small round window on top of the others that fills with the running
//! downloads. This file decides when it is there and where; `DropzoneWindow.tsx` draws it, and
//! links can be dropped on it (its window is still called "dropzone").

use crate::windows::{self, Rect};
use prism_core::manager::Core;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, WebviewWindow};
use tokio::sync::Notify;

pub const LABEL: &str = "dropzone";

/// A download has to run this long before the drop shows: a small file would only make it flash.
const SHOW_AFTER: Duration = Duration::from_millis(800);
/// How long it stays once nothing runs any more, showing how it ended. Longer than the pause
/// between two downloads of a queue.
const LINGER: Duration = Duration::from_secs(5);
/// How often it is looked after while something runs or it is on screen.
const LOOK: Duration = Duration::from_millis(250);
/// Left closer than this to an edge of the screen (at 100 %), it goes to the edge.
const NEAR: f64 = 40.0;

/// Whether the drop is on screen.
struct Follow {
    on: bool,
    running_since: Option<Instant>,
    until: Option<Instant>,
}

impl Follow {
    fn new(on: bool) -> Self {
        Self {
            on,
            running_since: None,
            until: None,
        }
    }

    fn step(&mut self, now: Instant, on: bool, active: bool) -> bool {
        let shown = self.on && self.until.is_some_and(|t| now < t);
        // Just switched on: shown for a moment even with nothing running, so it can be found.
        let switched_on = on && !self.on;
        self.on = on;
        let ran = if active {
            now - *self.running_since.get_or_insert(now)
        } else {
            self.running_since = None;
            Duration::ZERO
        };
        if switched_on || (active && (shown || ran >= SHOW_AFTER)) {
            self.until = Some(now + LINGER);
        }
        on && self.until.is_some_and(|t| now < t)
    }
}

/// Where a drop left at `window` comes to rest: whole on the screen it is mostly on (the nearest
/// one when its screen is gone), and at the edge when it is closer than `near` to it.
pub fn settle(window: Rect, screens: &[Rect], near: i32) -> (i32, i32) {
    let middle = |r: &Rect| {
        (
            i64::from(r.x) + i64::from(r.width) / 2,
            i64::from(r.y) + i64::from(r.height) / 2,
        )
    };
    let far = |s: &Rect| {
        let (a, b) = (middle(&window), middle(s));
        (a.0 - b.0).pow(2) + (a.1 - b.1).pow(2)
    };
    let Some(screen) = screens
        .iter()
        .max_by_key(|s| (window.overlap(s), std::cmp::Reverse(far(s))))
    else {
        return (window.x, window.y);
    };
    let inside = windows::fit_into_work_area(window, *screen);
    let to_edge = |at: i32, first: i32, last: i32| {
        if at - first < near {
            first
        } else if last - at < near {
            last
        } else {
            at
        }
    };
    (
        to_edge(
            inside.x,
            screen.x,
            screen.x + (screen.width - inside.width) as i32,
        ),
        to_edge(
            inside.y,
            screen.y,
            screen.y + (screen.height - inside.height) as i32,
        ),
    )
}

/// Something changed that may show the drop (a download started, the setting).
static CHANGED: Notify = Notify::const_new();

pub fn changed() {
    CHANGED.notify_one();
}

/// Looks after the drop as long as ADM runs. Asleep while nothing runs and it isn't shown.
pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let is_on = |app: &AppHandle| app.state::<Core>().settings().general.floating_drop;
        let mut follow = Follow::new(is_on(&app));
        let mut shown = false;
        let mut place = Place::default();
        loop {
            let on = is_on(&app);
            let active = app.state::<Core>().active_count() > 0;
            let wanted = follow.step(Instant::now(), on, active);
            if wanted != shown {
                shown = wanted;
                place = Place::default();
                if wanted {
                    if let Err(e) = windows::open(&app, LABEL, None) {
                        tracing::warn!("could not open the floating drop: {e}");
                    }
                } else if let Some(w) = app.get_webview_window(LABEL) {
                    windows::dispose(&w);
                }
            } else if shown && let Some(w) = app.get_webview_window(LABEL) {
                place.look(&w).await;
            }
            if shown || (on && active) {
                tokio::time::sleep(LOOK).await;
            } else {
                CHANGED.notified().await;
            }
        }
    });
}

/// Switches it on or off (the tray menu).
pub fn toggle(app: &AppHandle) {
    let core = app.state::<Core>();
    let on = !core.settings().general.floating_drop;
    if let Err(e) = core.update_settings(&serde_json::json!({ "general": { "floatingDrop": on } }))
    {
        tracing::warn!("could not switch the floating drop: {e:#}");
    }
    changed();
}

/// Follows the drop's window while it is on screen: whether the pointer is over it, and where it
/// was dragged to.
#[derive(Default)]
struct Place {
    hovered: bool,
    /// Where it was at the last look, and where it was last at rest.
    seen: Option<PhysicalPosition<i32>>,
    rest: Option<PhysicalPosition<i32>>,
}

impl Place {
    async fn look(&mut self, w: &WebviewWindow) {
        let (Ok(at), Ok(size)) = (w.outer_position(), w.outer_size()) else {
            return;
        };
        // The window never has the keyboard, and a Mac tells only the window that has it where
        // the pointer is: the page couldn't show its close button.
        if let Ok(p) = w.app_handle().cursor_position() {
            let over = p.x >= f64::from(at.x)
                && p.y >= f64::from(at.y)
                && p.x < f64::from(at.x) + f64::from(size.width)
                && p.y < f64::from(at.y) + f64::from(size.height);
            if over != self.hovered {
                self.hovered = over;
                let _ = w.emit_to(LABEL, "drop-hover", over);
            }
        }
        let still = self.seen.replace(at) == Some(at);
        let rest = *self.rest.get_or_insert(at);
        if at == rest || !still || crate::wheel::button_down() {
            return;
        }
        let window = Rect {
            x: at.x,
            y: at.y,
            width: size.width,
            height: size.height,
        };
        let (x, y) = settle(window, &screens(w), near(w));
        let core = w.state::<Core>();
        let calm = core.settings().appearance.motion == prism_core::settings::MotionPref::Reduced;
        slide(w, (at.x, at.y), (x, y), calm).await;
        let to = PhysicalPosition::new(x, y);
        self.seen = Some(to);
        self.rest = Some(to);
        if let Err(e) =
            core.update_settings(&serde_json::json!({ "general": { "floatingDropAt": [x, y] } }))
        {
            tracing::warn!("could not keep the floating drop's place: {e:#}");
        }
    }
}

async fn slide(w: &WebviewWindow, from: (i32, i32), to: (i32, i32), calm: bool) {
    const STEPS: i32 = 10;
    if !calm && from != to {
        for i in 1..STEPS {
            let left = 1.0 - f64::from(i) / f64::from(STEPS);
            let part = 1.0 - left * left * left;
            let at = |a: i32, b: i32| a + (f64::from(b - a) * part).round() as i32;
            let _ = w.set_position(PhysicalPosition::new(at(from.0, to.0), at(from.1, to.1)));
            tokio::time::sleep(Duration::from_millis(16)).await;
        }
    }
    let _ = w.set_position(PhysicalPosition::new(to.0, to.1));
}

fn near(w: &WebviewWindow) -> i32 {
    (NEAR * w.scale_factor().unwrap_or(1.0)) as i32
}

fn screens(w: &WebviewWindow) -> Vec<Rect> {
    let screens = w.available_monitors().unwrap_or_default();
    screens
        .iter()
        .map(|m| {
            let a = m.work_area();
            Rect {
                x: a.position.x,
                y: a.position.y,
                width: a.size.width,
                height: a.size.height,
            }
        })
        .collect()
}

/// Puts a new window where the drop was left; `false` when it never was moved.
pub fn put_back(w: &WebviewWindow) -> bool {
    let Some([x, y]) = w.state::<Core>().settings().general.floating_drop_at else {
        return false;
    };
    let Ok(size) = w.outer_size() else {
        return false;
    };
    let window = Rect {
        x,
        y,
        width: size.width,
        height: size.height,
    };
    let (x, y) = settle(window, &screens(w), near(w));
    w.set_position(PhysicalPosition::new(x, y)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn shows_while_something_runs_and_a_little_longer() {
        let t = Instant::now();
        let mut f = Follow::new(true);
        assert!(!f.step(t, true, false), "nothing runs");
        assert!(!f.step(t + ms(100), true, true), "just started");
        assert!(f.step(t + ms(1000), true, true));
        assert!(f.step(t + ms(60_000), true, true));
        assert!(f.step(t + ms(64_000), true, false), "shows how it ended");
        assert!(!f.step(t + ms(65_100), true, false));
        assert!(!f.step(t + ms(90_000), true, false));
    }

    #[test]
    fn a_small_file_does_not_make_it_flash() {
        let t = Instant::now();
        let mut f = Follow::new(true);
        assert!(!f.step(t, true, true));
        assert!(!f.step(t + ms(500), true, true));
        assert!(!f.step(t + ms(750), true, false));
        // The next one counts from its own start.
        assert!(!f.step(t + ms(1000), true, true));
        assert!(f.step(t + ms(1900), true, true));
    }

    #[test]
    fn stays_between_two_downloads_of_a_queue() {
        let t = Instant::now();
        let mut f = Follow::new(true);
        f.step(t, true, true);
        assert!(f.step(t + ms(1000), true, true));
        assert!(f.step(t + ms(3000), true, false));
        // The second one has only just started, and it is still there.
        assert!(f.step(t + ms(3100), true, true));
        assert!(f.step(t + ms(8000), true, true));
        assert!(f.step(t + ms(12_000), true, false));
    }

    #[test]
    fn switching_it_on_shows_where_it_is_and_off_hides_it_at_once() {
        let t = Instant::now();
        let mut f = Follow::new(false);
        assert!(!f.step(t, false, true));
        assert!(!f.step(t + ms(5000), false, true), "off");
        assert!(
            f.step(t + ms(6000), true, false),
            "switched on, nothing runs"
        );
        assert!(!f.step(t + ms(11_100), true, false));
        f.step(t + ms(12_000), true, true);
        assert!(f.step(t + ms(13_000), true, true));
        assert!(!f.step(t + ms(13_100), false, true));
        // It was already on when ADM started: nothing to show.
        assert!(!Follow::new(true).step(t, true, false));
    }

    const SCREEN: Rect = Rect {
        x: 0,
        y: 25,
        width: 1440,
        height: 800,
    };
    const LEFT: Rect = Rect {
        x: -1920,
        y: 0,
        width: 1920,
        height: 1040,
    };

    fn at(x: i32, y: i32) -> Rect {
        Rect {
            x,
            y,
            width: 112,
            height: 112,
        }
    }

    #[test]
    fn goes_to_an_edge_it_is_near() {
        let s = [SCREEN];
        assert_eq!(settle(at(600, 300), &s, 40), (600, 300), "in the middle");
        assert_eq!(settle(at(1300, 300), &s, 40), (1328, 300));
        assert_eq!(settle(at(30, 300), &s, 40), (0, 300));
        assert_eq!(settle(at(1310, 700), &s, 40), (1328, 713), "a corner");
        assert_eq!(settle(at(600, 40), &s, 40), (600, 25), "under the menu bar");
    }

    #[test]
    fn stays_whole_on_a_screen_that_is_there() {
        assert_eq!(settle(at(1400, 900), &[SCREEN], 40), (1328, 713));
        let both = [SCREEN, LEFT];
        assert_eq!(settle(at(-1000, 500), &both, 40), (-1000, 500));
        // The left screen was unplugged.
        assert_eq!(settle(at(-1000, 500), &[SCREEN], 40), (0, 500));
        assert_eq!(settle(at(5, 6), &[], 40), (5, 6), "no screen known");
    }
}
