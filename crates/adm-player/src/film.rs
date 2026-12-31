//! Brings the engine, the window and ADM together.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde_json::json;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::platform::macos::EventLoopExtMacOS;

use crate::talk::{FromAdm, FromPage, Open, ToAdm, say};
use crate::vlc::{State, Track, Vlc};
use crate::{lock, window};

/// How often the page is told where the film is.
const BEAT: Duration = Duration::from_millis(200);
const PLACE_EVERY: Duration = Duration::from_secs(5);
/// A film that waits for bytes and hasn't moved for so long doesn't hear a jump: VLC sits in
/// its reading until they come, which may be never.
const DEAF: Duration = Duration::from_millis(800);
/// VLC may take this long to stop; then the process ends without it.
const LAST: Duration = Duration::from_millis(1200);

enum News {
    Adm(FromAdm),
    /// ADM is gone.
    Alone,
    Page(FromPage),
}

/// A jump whose picture hasn't come yet: until then the film is said to be there already.
struct Aim {
    at: i64,
    was: i64,
    moves: u8,
}

/// Whether the film gets on.
struct Stands {
    time: i64,
    since: Instant,
    /// ADM says that it waits for bytes.
    waits: bool,
}

impl Stands {
    fn new() -> Self {
        Self {
            time: -1,
            since: Instant::now(),
            waits: false,
        }
    }

    fn look(&mut self, time: i64) {
        if time != self.time {
            (self.time, self.since) = (time, Instant::now());
        }
    }

    fn is_deaf(&self) -> bool {
        self.waits && self.since.elapsed() >= DEAF
    }
}

/// What VLC has to do in order, away from the window: stopping can take its time.
enum Work {
    Play(Box<Open>),
    End,
}

/// The way to that thread.
struct Queue {
    to: mpsc::Sender<Work>,
    open: Arc<AtomicUsize>,
}

impl Queue {
    fn send(&self, job: Work) {
        self.open.fetch_add(1, Ordering::Release);
        let _ = self.to.send(job);
    }

    /// While VLC stops and starts it must not be asked anything from here: it would wait for
    /// this thread, which would wait for it.
    fn is_busy(&self) -> bool {
        self.open.load(Ordering::Acquire) > 0
    }
}

struct Playing {
    open: Option<Box<Open>>,
    volume: i32,
    muted: bool,
    rate: f32,
    aim: Option<Aim>,
    stands: Stands,
    /// The picture has been there.
    shown: bool,
    audio: (i32, Vec<Track>),
    subs: (i32, Vec<Track>),
    told: Instant,
}

fn given(name: &str) -> Option<PathBuf> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let at = args.iter().position(|a| a == name)?;
    args.get(at + 1).map(PathBuf::from)
}

fn asked(name: &str) -> bool {
    std::env::args_os().any(|a| a == name)
}

pub fn run() -> Result<()> {
    let engine = given("--engine").context("--engine is missing")?;
    let own = std::env::current_exe()?.canonicalize()?;
    // …/ADM Film.app/Contents/MacOS/adm-player
    let contents = own.parent().and_then(|p| p.parent()).context("no folder")?;
    let page = given("--page").unwrap_or_else(|| contents.join("Resources/page"));
    let vlc = Arc::new(Vlc::load(&engine)?);
    if asked("--check") {
        println!("{}, {} plugins", vlc.version(), Vlc::warm(&engine));
        return Ok(());
    }

    let loud = asked("--loud");
    let mut events = EventLoopBuilder::<News>::with_user_event().build();
    // A test doesn't take the keyboard from whoever is working here.
    events.set_activate_ignoring_other_apps(!loud);
    let proxy = events.create_proxy();
    let from_page = move |m: String| match serde_json::from_str(&m) {
        Ok(m) => _ = proxy.send_event(News::Page(m)),
        Err(e) => eprintln!("the page said {m}: {e}"),
    };
    let mut film = window::open(&events, page.clone(), !loud, from_page)?;
    lock::shut(
        &engine,
        if page.starts_with(contents) {
            contents
        } else {
            &page
        },
    )?;
    if asked("--try-lock") {
        for (what, went) in lock::try_it() {
            println!("{what} {went}");
        }
        return Ok(());
    }

    let proxy = events.create_proxy();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            match serde_json::from_str(&line) {
                Ok(m) => _ = proxy.send_event(News::Adm(m)),
                Err(e) => eprintln!("ADM's line wasn't understood: {e}"),
            }
        }
        let _ = proxy.send_event(News::Alone);
        // The loop hears nothing while a panel is open or VLC holds it up.
        std::thread::sleep(LAST + Duration::from_millis(600));
        std::process::exit(0);
    });

    // SAFETY: the view lives in `film`, which is moved into the loop and never dropped before
    // the process ends.
    unsafe { vlc.draw_into(objc2::rc::Retained::as_ptr(&film.view).cast_mut().cast()) };
    let (work, jobs) = mpsc::channel::<Work>();
    let work = Queue {
        to: work,
        open: Arc::default(),
    };
    let (engine, open) = (vlc.clone(), work.open.clone());
    std::thread::spawn(move || {
        for job in jobs {
            engine.stop();
            match job {
                Work::Play(o) => {
                    let sound = o.sound.as_deref();
                    if let Err(e) = engine.play(&o.url, sound, o.at_ms, &o.subtitles) {
                        eprintln!("the film didn't start: {e:#}");
                    }
                }
                Work::End => std::process::exit(0),
            }
            open.fetch_sub(1, Ordering::Release);
        }
    });

    let mut now = Playing {
        open: None,
        volume: 100,
        muted: false,
        rate: 1.0,
        aim: None,
        stands: Stands::new(),
        shown: false,
        audio: (-1, vec![]),
        subs: (-1, vec![]),
        told: Instant::now(),
    };
    let mut page = Page::default();
    let mut fitted = false;
    let mut ending = false;
    let mut beat = Instant::now();
    events.run(move |event, _, flow| {
        *flow = ControlFlow::WaitUntil(beat + BEAT);
        let mut end = false;
        // After something was done the page hears of it at once.
        let mut news = matches!(event, Event::UserEvent(_));
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => end = true,
            Event::WindowEvent {
                event: WindowEvent::Focused(true),
                ..
            } => _ = film.web.focus(),
            Event::UserEvent(News::Alone | News::Adm(FromAdm::End)) => end = true,
            Event::UserEvent(News::Adm(FromAdm::Front)) => {
                film.to_front(!loud);
                // More of the film may be there than when it couldn't be opened.
                if !work.is_busy() && vlc.state() == State::Error {
                    now.again(now.open.as_ref().map_or(0, |o| o.at_ms), &work);
                }
            }
            Event::UserEvent(News::Adm(FromAdm::Adm(state))) => {
                news = false;
                now.stands.waits = state["waiting"] == true;
                if let Some(state) = page.adm(json!({ "adm": state })) {
                    film.tell(&state);
                }
            }
            Event::UserEvent(News::Adm(FromAdm::Open(open))) => {
                if !work.is_busy() {
                    now.leave(&vlc);
                }
                film.window.set_title(&open.title);
                if let Some(opened) = page.open(json!({ "open": open.page })) {
                    film.tell(&opened);
                }
                let open = Box::new(open);
                now.begin(open.clone());
                work.send(Work::Play(open));
                film.to_front(!loud);
            }
            Event::UserEvent(News::Page(FromPage::Ready)) => {
                page.listens().iter().for_each(|news| film.tell(news));
                say(&ToAdm::Ready);
            }
            Event::UserEvent(News::Page(FromPage::Close)) => end = true,
            Event::UserEvent(News::Adm(FromAdm::Press(p))) if loud => {
                now.does(p, &vlc, &film, &work)
            }
            Event::UserEvent(News::Page(p)) => now.does(p, &vlc, &film, &work),
            _ => {}
        }
        if end && !ending {
            ending = true;
            if !work.is_busy() {
                now.leave(&vlc);
            }
            say(&ToAdm::Closed);
            film.window.set_visible(false);
            film.stay_awake(false);
            work.send(Work::End);
            std::thread::spawn(|| {
                std::thread::sleep(LAST);
                std::process::exit(0);
            });
        }
        if ending || !news && beat.elapsed() < BEAT {
            return;
        }
        beat = Instant::now();
        *flow = ControlFlow::WaitUntil(beat + BEAT);
        if now.open.is_none() {
            return;
        }
        if work.is_busy() {
            if page.ready {
                film.tell(&now.starting(film.is_full()));
            }
            return;
        }
        let state = vlc.state();
        now.stands.look(vlc.time());
        if vlc.shows() && !now.shown {
            now.shown = true;
            // Only now there is something they work on.
            vlc.volume(now.volume, now.muted);
            vlc.rate(now.rate);
        }
        if now.shown
            && !fitted
            && let Some(size) = vlc.size()
        {
            fitted = true;
            film.fit(size);
        }
        film.stay_awake(state == State::Playing);
        if now.told.elapsed() > PLACE_EVERY {
            now.tell_place(&vlc);
        }
        if loud {
            // For the tests, and for looking into a film that misbehaves.
            eprintln!(
                "{} seen {}",
                now.for_page(&vlc, state, film.is_full()),
                film.is_seen()
            );
        }
        if page.ready {
            film.tell(&now.for_page(&vlc, state, film.is_full()));
        }
    });
}

/// What ADM says before the page listens is kept for it. A download that rests is told of only
/// once, so nothing may be lost.
#[derive(Default)]
struct Page {
    ready: bool,
    early: Vec<serde_json::Value>,
}

impl Page {
    /// Another film; what was said of the one before is of no use. Given back when it can be told.
    fn open(&mut self, opened: serde_json::Value) -> Option<serde_json::Value> {
        self.early.clear();
        self.now_or_later(opened)
    }

    fn adm(&mut self, state: serde_json::Value) -> Option<serde_json::Value> {
        self.early.retain(|news| news.get("adm").is_none());
        self.now_or_later(state)
    }

    fn now_or_later(&mut self, news: serde_json::Value) -> Option<serde_json::Value> {
        if self.ready {
            return Some(news);
        }
        self.early.push(news);
        None
    }

    fn listens(&mut self) -> Vec<serde_json::Value> {
        self.ready = true;
        std::mem::take(&mut self.early)
    }
}

impl Playing {
    fn begin(&mut self, open: Box<Open>) {
        self.open = Some(open);
        self.aim = None;
        self.stands = Stands::new();
        self.shown = false;
        self.audio = (-1, vec![]);
        self.subs = (-1, vec![]);
        self.told = Instant::now();
    }

    /// Before another film, and at the end.
    fn leave(&mut self, vlc: &Vlc) {
        if self.open.is_some() {
            self.tell_place(vlc);
        }
    }

    fn tell_place(&mut self, vlc: &Vlc) {
        self.told = Instant::now();
        let length_ms = vlc.length();
        // Nothing is known of the place before the first picture.
        if !self.shown || length_ms == 0 {
            return;
        }
        let at_ms = match vlc.state() {
            State::Ended => length_ms,
            _ => self.time(vlc),
        };
        let session = self
            .open
            .as_ref()
            .map_or_else(String::new, |o| o.session.clone());
        say(&ToAdm::Place {
            session,
            at_ms,
            length_ms,
        });
    }

    fn time(&mut self, vlc: &Vlc) -> i64 {
        let time = vlc.time();
        if let Some(aim) = &mut self.aim {
            if time != aim.was {
                aim.was = time;
                aim.moves += 1;
            }
            let near = (time - aim.at).abs() < 15_000;
            if aim.moves == 0 || aim.moves == 1 && !near {
                return aim.at;
            }
            self.aim = None;
        }
        time
    }

    /// What the page is told while VLC can't be asked.
    fn starting(&self, full: bool) -> serde_json::Value {
        json!({ "vlc": {
            "time": self.open.as_ref().map_or(0, |o| o.at_ms),
            "length": 0,
            "state": State::Opening,
            "shows": false,
            "volume": self.volume,
            "muted": self.muted,
            "rate": self.rate,
            "full": full,
            "audio": [],
            "audioId": -1,
            "subs": [],
            "subId": -1,
        }})
    }

    fn for_page(&mut self, vlc: &Vlc, state: State, full: bool) -> serde_json::Value {
        // Asking for the names makes lists each time; the numbers change by themselves.
        self.audio = vlc.audio();
        self.subs = vlc.subtitles();
        json!({ "vlc": {
            "time": if state == State::Ended { vlc.length() } else { self.time(vlc) },
            "length": vlc.length(),
            "state": state,
            "shows": self.shown,
            "volume": self.volume,
            "muted": self.muted,
            "rate": self.rate,
            "full": full,
            "audio": self.audio.1,
            "audioId": self.audio.0,
            "subs": self.subs.1,
            "subId": self.subs.0,
        }})
    }

    /// Plays the film anew from there: one that has ended can't jump.
    fn again(&mut self, at_ms: i64, work: &Queue) {
        if let Some(open) = &mut self.open {
            open.at_ms = at_ms;
            let open = open.clone();
            self.begin(open.clone());
            work.send(Work::Play(open));
        }
    }

    fn does(&mut self, what: FromPage, vlc: &Vlc, film: &window::Film, work: &Queue) {
        if work.is_busy() {
            match what {
                // Used as soon as there is a picture.
                FromPage::Volume { to } => (self.volume, self.muted) = (to as i32, false),
                FromPage::Mute { on } => self.muted = on,
                FromPage::Rate { to } => self.rate = to,
                FromPage::Pause { .. }
                | FromPage::Seek { .. }
                | FromPage::Audio { .. }
                | FromPage::Sub { .. }
                | FromPage::Subfile => {}
                what => does_without_vlc(&what, film),
            }
            return;
        }
        let ended = matches!(vlc.state(), State::Ended | State::Stopped);
        match what {
            FromPage::Pause { on: false } if ended => self.again(0, work),
            FromPage::Pause { on } => {
                vlc.pause(on);
                self.tell_place(vlc);
            }
            FromPage::Seek { ms } if ended => self.again(ms as i64, work),
            FromPage::Seek { ms } if self.stands.is_deaf() => {
                // Its answer is an `open`; one is enough.
                self.stands = Stands::new();
                say(&ToAdm::Anew { at_ms: ms as i64 });
            }
            FromPage::Seek { ms } => {
                let at = (ms as i64).max(0);
                self.aim = Some(Aim {
                    at,
                    was: vlc.time(),
                    moves: 0,
                });
                vlc.seek(at);
            }
            FromPage::Volume { to } => {
                self.volume = to as i32;
                self.muted = false;
                vlc.volume(self.volume, false);
            }
            FromPage::Mute { on } => {
                self.muted = on;
                vlc.volume(self.volume, on);
            }
            FromPage::Rate { to } => {
                self.rate = to;
                vlc.rate(to);
            }
            FromPage::Audio { id } => vlc.set_audio(id),
            FromPage::Sub { id } => vlc.set_subtitles(id),
            FromPage::Subfile => {
                if let Some(file) = film.pick_subtitle() {
                    vlc.subtitle(&file);
                }
            }
            what => does_without_vlc(&what, film),
        }
    }
}

fn does_without_vlc(what: &FromPage, film: &window::Film) {
    match what {
        FromPage::Full { on } => film.full(*on),
        FromPage::Controls { on } => film.buttons(*on),
        FromPage::Drag => _ = film.window.drag_window(),
        FromPage::Resume => say(&ToAdm::Resume),
        FromPage::Retry => say(&ToAdm::Retry),
        FromPage::Show => say(&ToAdm::Show),
        _ => {}
    }
}

#[cfg(test)]
mod page_tests {
    use super::*;

    #[test]
    fn only_a_film_that_waits_and_stands_is_deaf() {
        let mut s = Stands::new();
        s.look(5);
        s.since -= DEAF;
        assert!(!s.is_deaf(), "paused by hand it hears everything");
        s.waits = true;
        assert!(s.is_deaf());
        s.look(6);
        assert!(!s.is_deaf());
    }

    #[test]
    fn what_comes_before_the_page_listens_is_kept() {
        let mut page = Page::default();
        assert_eq!(page.open(json!({ "open": 1 })), None);
        assert_eq!(page.adm(json!({ "adm": "paused" })), None);
        // Another film before the page is there at all.
        assert_eq!(page.open(json!({ "open": 2 })), None);
        assert_eq!(page.adm(json!({ "adm": "coming" })), None);
        assert_eq!(page.adm(json!({ "adm": "paused" })), None);
        assert_eq!(
            page.listens(),
            [json!({ "open": 2 }), json!({ "adm": "paused" })]
        );
        assert_eq!(page.adm(json!({ "adm": 3 })), Some(json!({ "adm": 3 })));
        assert_eq!(page.open(json!({ "open": 3 })), Some(json!({ "open": 3 })));
        assert!(page.listens().is_empty());
    }
}
