//! The whole program with VLC's real engine and a real film. Opens a window, so only by hand:
//!
//! `ADM_VLC_DIR=<lib and plugins> ADM_FILM=<a film of about a minute, with sound>
//!  ADM_PAGE=app/dist-player cargo test -p adm-player --test film -- --ignored --nocapture`
#![cfg(target_os = "macos")]

use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// Serves the film as ADM does; while `held`, it keeps the reader waiting.
fn serve(film: String, held: Arc<AtomicBool>) -> String {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/k/film", server.local_addr().unwrap());
    std::thread::spawn(move || {
        for reader in server.incoming().flatten() {
            let (film, held) = (film.clone(), held.clone());
            std::thread::spawn(move || answer(reader, &film, &held));
        }
    });
    url
}

fn answer(mut to: TcpStream, film: &str, held: &AtomicBool) -> std::io::Result<()> {
    let mut from = 0;
    for line in BufReader::new(to.try_clone()?).lines() {
        let line = line?.to_ascii_lowercase();
        if let Some(r) = line.strip_prefix("range: bytes=") {
            from = r.split('-').next().unwrap().parse().unwrap();
        }
        if line.is_empty() {
            break;
        }
    }
    let mut file = std::fs::File::open(film)?;
    let size = file.metadata()?.len();
    file.seek(SeekFrom::Start(from))?;
    write!(
        to,
        "HTTP/1.1 206 Partial Content\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nContent-Range: bytes {from}-{}/{size}\r\nConnection: close\r\n\r\n",
        size - from,
        size - 1
    )?;
    let mut buf = vec![0; 64 * 1024];
    loop {
        while held.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(20));
        }
        match file.read(&mut buf)? {
            0 => return Ok(()),
            n => to.write_all(&buf[..n])?,
        }
    }
}

struct Window {
    child: Child,
    adm: Option<ChildStdin>,
    said: Arc<Mutex<Vec<Value>>>,
    vlc: Arc<Mutex<Value>>,
}

impl Window {
    fn open() -> Window {
        let mut child = Command::new(env!("CARGO_BIN_EXE_adm-player"))
            .args(["--engine", &std::env::var("ADM_VLC_DIR").unwrap()])
            .args(["--page", &std::env::var("ADM_PAGE").unwrap(), "--loud"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (said, vlc): (Arc<Mutex<Vec<Value>>>, Arc<Mutex<Value>>) = Default::default();
        let (out, err) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
        let (to_said, to_vlc) = (said.clone(), vlc.clone());
        std::thread::spawn(move || {
            for l in BufReader::new(out).lines().map_while(Result::ok) {
                to_said
                    .lock()
                    .unwrap()
                    .push(serde_json::from_str(&l).unwrap());
            }
        });
        std::thread::spawn(move || {
            for l in BufReader::new(err).lines().map_while(Result::ok) {
                match l
                    .split_once(" seen ")
                    .and_then(|(j, _)| serde_json::from_str(j).ok())
                {
                    Some::<Value>(j) => *to_vlc.lock().unwrap() = j["vlc"].clone(),
                    None => println!("{l}"),
                }
            }
        });
        let adm = child.stdin.take();
        Window {
            child,
            adm,
            said,
            vlc,
        }
    }

    fn tell(&mut self, what: Value) {
        writeln!(self.adm.as_mut().unwrap(), "{what}").unwrap();
    }

    fn press(&mut self, what: Value) {
        self.tell(json!({ "press": what }));
    }

    fn until(&self, what: &str, is: impl Fn(&Value) -> bool) -> Value {
        let begun = Instant::now();
        loop {
            let now = self.vlc.lock().unwrap().clone();
            if is(&now) {
                println!("{what}: {:?}", begun.elapsed());
                return now;
            }
            assert!(begun.elapsed() < Duration::from_secs(25), "{what}: {now}");
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    fn has_said(&self, is: impl Fn(&Value) -> bool) -> bool {
        self.said.lock().unwrap().iter().any(is)
    }

    /// ADM is gone; the window has to go too.
    fn leave(mut self) {
        drop(self.adm.take());
        let begun = Instant::now();
        while self.child.try_wait().unwrap().is_none() {
            assert!(begun.elapsed() < Duration::from_secs(2), "it stays open");
            std::thread::sleep(Duration::from_millis(20));
        }
        println!("closed: {:?}", begun.elapsed());
        assert!(self.has_said(|s| s == "closed"));
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

#[test]
#[ignore = "opens a window; needs VLC's engine and a film"]
fn ends_with_adm_while_a_file_is_chosen() {
    let held = Arc::new(AtomicBool::new(false));
    let url = serve(std::env::var("ADM_FILM").unwrap(), held);
    let mut w = Window::open();
    w.press(json!({"do": "mute", "on": true}));
    w.tell(
        json!({"open": {"session": "s", "url": url, "title": "Test", "page": {"title": "Test",
        "seekable": true, "lang": "en", "rtl": false, "motion": true, "texts": {}}}}),
    );
    w.until("plays", |v| near(v, 1_000));
    // Its own loop hears nothing as long as the panel is open.
    w.press(json!({"do": "subfile"}));
    std::thread::sleep(Duration::from_secs(1));
    drop(w.adm.take());
    let begun = Instant::now();
    while w.child.try_wait().unwrap().is_none() {
        assert!(begun.elapsed() < Duration::from_secs(4), "it stays open");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
#[ignore = "needs VLC's engine"]
fn the_lock_holds() {
    let here = TcpListener::bind("127.0.0.1:0").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_adm-player"))
        .args(["--engine", &std::env::var("ADM_VLC_DIR").unwrap()])
        .args([
            "--page",
            &std::env::var("ADM_PAGE").unwrap(),
            "--loud",
            "--try-lock",
        ])
        .env(
            "ADM_TRY_PORT",
            here.local_addr().unwrap().port().to_string(),
        )
        .output()
        .unwrap();
    let said = String::from_utf8(out.stdout).unwrap();
    println!("{said}");
    let (others, last) = said.trim().rsplit_once('\n').unwrap();
    assert_eq!(last, "here true");
    assert!(others.lines().count() >= 7 && others.lines().all(|l| l.ends_with(" false")));
}

fn near(v: &Value, ms: i64) -> bool {
    v["shows"] == true && (v["time"].as_i64().unwrap_or(-1) - ms).abs() < 3_000
}

#[test]
#[ignore = "opens a window; needs VLC's engine and a film"]
fn plays_and_obeys() {
    let film = std::env::var("ADM_FILM").unwrap();
    let held = Arc::new(AtomicBool::new(false));
    let url = serve(film, held.clone());
    let dir = tempfile::tempdir().unwrap();
    let subtitle = dir.path().join("ş b.srt");
    std::fs::write(&subtitle, "1\n00:00:01,000 --> 00:00:58,000\nMerhaba\n").unwrap();
    let mut w = Window::open();
    let open = |at: i64, subtitles: Value| {
        json!({"open": {"session": "s", "url": url, "title": "Test", "atMs": at, "subtitles": subtitles,
            "page": {"title": "Test", "seekable": true, "lang": "en", "rtl": false, "motion": true, "texts": {}}}})
    };
    w.press(json!({"do": "mute", "on": true}));
    w.tell(open(20_000, json!([subtitle])));
    let v = w.until("opens where it was left", |v| near(v, 21_000));
    let length = v["length"].as_i64().unwrap();
    assert_eq!(
        (&v["muted"], &v["state"]),
        (&json!(true), &json!("playing"))
    );

    let v = w.until("has the subtitle", |v| v["subId"].as_i64() >= Some(0));
    assert!(v["subs"].as_array().unwrap().len() > 1);
    w.press(json!({"do": "sub", "id": -1}));
    w.until("no subtitle", |v| v["subId"] == -1);

    w.press(json!({"do": "pause", "on": true}));
    let v = w.until("pauses", |v| v["state"] == "paused");
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(w.vlc.lock().unwrap()["time"], v["time"]);
    assert!(w.has_said(|s| s["place"]["atMs"] == v["time"]));
    w.press(json!({"do": "pause", "on": false}));
    w.until("goes on", |n| {
        n["state"] == "playing" && n["time"].as_i64() > v["time"].as_i64()
    });

    w.press(json!({"do": "rate", "to": 2.0}));
    let before = w.vlc.lock().unwrap()["time"].as_i64().unwrap();
    std::thread::sleep(Duration::from_secs(3));
    let went = w.vlc.lock().unwrap()["time"].as_i64().unwrap() - before;
    assert!(went > 4_500, "{went} ms in 3 s at double speed");
    w.press(json!({"do": "rate", "to": 1.0}));

    // Into what isn't there yet: it is said to be there at once, and waits.
    held.store(true, Ordering::Relaxed);
    w.press(json!({"do": "seek", "ms": 45_000}));
    std::thread::sleep(Duration::from_millis(1500));
    assert!(near(&w.vlc.lock().unwrap(), 45_000));
    held.store(false, Ordering::Relaxed);
    w.until("goes on there", |v| {
        v["time"].as_i64() > Some(46_500) && near(v, 47_500)
    });

    w.press(json!({"do": "seek", "ms": length - 1500}));
    w.until("ends", |v| v["state"] == "ended");
    w.press(json!({"do": "pause", "on": false}));
    w.until("plays again from the start", |v| {
        near(v, 1_000) && v["state"] == "playing"
    });

    w.tell(open(10_000, json!([])));
    w.until("another film in the same window", |v| {
        near(v, 11_000) && v["subs"] == json!([])
    });

    // ADM ends while VLC waits for bytes.
    held.store(true, Ordering::Relaxed);
    w.tell(open(30_000, json!([])));
    std::thread::sleep(Duration::from_secs(1));
    w.leave();
}
