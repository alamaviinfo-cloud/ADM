//! Watching a film while it comes: the local address against a real download.

use std::path::Path;
use std::time::{Duration, Instant};

use prism_core::manager::{Core, CoreOptions, NewItem, StartMode};
use prism_core::model::Status;
use prism_core::play::{Film, PlayStatus};
use prism_testserver::{ServerConfig, TestServer, expected_bytes, expected_sha256, sha256_hex};
use reqwest::{Client, StatusCode};
use serde_json::json;

const MIB: u64 = 1 << 20;
const SEED: u64 = 9;

struct Set {
    core: Core,
    server: TestServer,
    dir: tempfile::TempDir,
    http: Client,
}

async fn set() -> Set {
    set_with(ServerConfig::default()).await
}

async fn set_with(config: ServerConfig) -> Set {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::start(CoreOptions {
        data_dir: dir.path().join("data"),
        ipc: false,
        clipboard: false,
    })
    .await
    .unwrap();
    core.update_settings(&json!({
        "downloads": {"defaultDir": dir.path().join("dl"), "useCategoryFolders": false},
        "antivirus": {"enabled": false},
    }))
    .unwrap();
    Set {
        core,
        server: TestServer::start(config).await.unwrap(),
        dir,
        http: Client::builder().no_proxy().build().unwrap(),
    }
}

impl Set {
    fn add(&self, name: &str, size: u64, more: &str) -> String {
        let url = format!("/file/{name}?size={size}&seed={SEED}{more}");
        let item = NewItem {
            url: self.server.url(&url),
            ..Default::default()
        };
        self.core.add_items(vec![item], StartMode::Now).unwrap()[0]
            .id
            .clone()
    }

    fn status(&self, id: &str) -> Status {
        self.core.item(id).unwrap().status
    }

    async fn until(&self, what: &str, ready: impl Fn() -> bool) {
        let begun = Instant::now();
        while !ready() {
            assert!(begun.elapsed() < Duration::from_secs(25), "{what}");
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    }

    async fn done(&self, id: &str) {
        self.until("finished", || self.status(id) == Status::Completed)
            .await;
    }

    async fn open(&self, id: &str) -> Film {
        let begun = Instant::now();
        loop {
            match self.core.play_open(id, None).await {
                Ok(f) => return f,
                Err(e) => assert!(begun.elapsed() < Duration::from_secs(5), "{e}"),
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    }

    async fn get(&self, film: &Film, range: &str) -> reqwest::Response {
        let r = self.http.get(&film.url).header("range", range);
        r.send().await.unwrap()
    }
}

fn part(from: u64, to: u64) -> Vec<u8> {
    expected_bytes(SEED, from..to)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_finished_file_is_served_in_ranges() {
    let s = set().await;
    let id = s.add("Film%20%23%31%20%22%D9%81%22.mkv", 3 * MIB, "");
    s.done(&id).await;
    let film = s.open(&id).await;
    assert!(film.seekable && film.size == Some(3 * MIB));
    let whole = s.http.get(&film.url).send().await.unwrap();
    assert_eq!(whole.status(), StatusCode::OK);
    assert_eq!(whole.content_length(), Some(3 * MIB));
    assert!(whole.bytes().await.unwrap() == part(0, 3 * MIB));
    let r = s.get(&film, "bytes=1000-1999").await;
    assert_eq!(r.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        r.headers()["content-range"],
        format!("bytes 1000-1999/{}", 3 * MIB)
    );
    assert!(r.bytes().await.unwrap() == part(1000, 2000));
    let r = s.get(&film, &format!("bytes={}-", 3 * MIB - 5)).await;
    assert!(r.bytes().await.unwrap() == part(3 * MIB - 5, 3 * MIB));
    let r = s.get(&film, &format!("bytes={}-", 3 * MIB)).await;
    assert_eq!(r.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    let r = s.http.head(&film.url).send().await.unwrap();
    assert_eq!(r.headers()["content-length"], (3 * MIB).to_string());
    assert_eq!(
        s.core.play_state(&film.session).unwrap().status,
        PlayStatus::Done
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn missing_bytes_are_waited_for() {
    let s = set().await;
    // 16 s in all.
    let size = 64 * MIB;
    let id = s.add("film.mkv", size, "&throttle=512K");
    let film = s.open(&id).await;
    // In the middle of what one connection has to do: 10 s away without being asked for.
    let at = size * 3 / 4 + 5 * MIB + 4321;
    let begun = Instant::now();
    let r = s
        .get(&film, &format!("bytes={at}-{}", at + 200_000 - 1))
        .await;
    assert!(r.bytes().await.unwrap() == part(at, at + 200_000));
    assert!(
        begun.elapsed() < Duration::from_secs(4),
        "{:?}",
        begun.elapsed()
    );
    let state = || s.core.play_state(&film.session).unwrap();
    let now = state();
    assert_eq!(now.status, PlayStatus::Downloading);
    assert!(now.ranges.iter().any(|r| r.contains(&at)), "{now:?}");
    // The rest comes, too. On a busy computer this place is there before any other.
    while state().ranges.len() < 2 {
        assert!(begun.elapsed() < Duration::from_secs(10), "{:?}", state());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    s.core.play_close(&film.session);
    s.core.delete_items(&[id], true, false).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_name_changes_at_the_end() {
    let s = set().await;
    let size = 12 * MIB;
    let id = s.add("film.mkv", size, "&throttle=512K");
    let film = s.open(&id).await;
    // From the first byte to the last, while the download ends and its file is renamed.
    let all = s.get(&film, "bytes=0-").await.bytes().await.unwrap();
    assert_eq!(sha256_hex(&all), expected_sha256(SEED, size));
    s.done(&id).await;
    let file = std::fs::read(s.core.item(&id).unwrap().path()).unwrap();
    assert_eq!(sha256_hex(&file), expected_sha256(SEED, size));
    // The same address goes on.
    let r = s.get(&film, "bytes=5-9").await;
    assert!(r.bytes().await.unwrap() == part(5, 10));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_with_the_address() {
    let s = set().await;
    let id = s.add("film.mkv", MIB, "");
    s.done(&id).await;
    let film = s.open(&id).await;
    let status = async |r: reqwest::RequestBuilder| r.send().await.unwrap().status();
    let base = film.url.split(&film.session).next().unwrap();
    for other in [
        base.to_string(),
        format!("{base}{}/film.mkv", "0".repeat(64)),
        format!("{base}{}", film.session),
        format!("{}/../../etc/passwd", film.url),
    ] {
        assert_eq!(
            status(s.http.get(&other)).await,
            StatusCode::NOT_FOUND,
            "{other}"
        );
    }
    assert_eq!(
        status(s.http.post(&film.url)).await,
        StatusCode::METHOD_NOT_ALLOWED
    );
    assert!(film.session.len() == 64 && base.starts_with("http://127.0.0.1:"));
    s.core.play_close(&film.session);
    assert_eq!(status(s.http.get(&film.url)).await, StatusCode::NOT_FOUND);
    assert!(s.core.play_state(&film.session).is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pause_is_waited_out() {
    let s = set().await;
    let size = 48 * MIB;
    let id = s.add("film.mkv", size, "&throttle=512K");
    let film = s.open(&id).await;
    s.until("something is there", || {
        !s.core.play_state(&film.session).unwrap().ranges.is_empty()
    })
    .await;
    s.core.pause_items(std::slice::from_ref(&id));
    s.until("paused", || s.status(&id) == Status::Paused).await;
    let now = s.core.play_state(&film.session).unwrap();
    assert_eq!(now.status, PlayStatus::Paused);
    assert!(!now.ranges.is_empty(), "what is there is still known");
    // What is there can be watched.
    let first = now.ranges[0].clone();
    let to = first.end.min(first.start + 50_000);
    let r = s
        .get(&film, &format!("bytes={}-{}", first.start, to - 1))
        .await;
    assert!(r.bytes().await.unwrap() == part(first.start, to));
    // The rest waits, and goes on by itself.
    let at = size - 100_000;
    let rest = tokio::spawn({
        let r = s
            .http
            .get(&film.url)
            .header("range", format!("bytes={at}-"));
        async move { r.send().await.unwrap().bytes().await.unwrap() }
    });
    s.until("it says that it waits", || {
        s.core.play_state(&film.session).unwrap().waiting
    })
    .await;
    assert!(!rest.is_finished());
    s.core.start_items(std::slice::from_ref(&id));
    let rest = tokio::time::timeout(Duration::from_secs(8), rest).await;
    assert!(rest.expect("goes on after the pause").unwrap() == part(at, size));
    assert!(!s.core.play_state(&film.session).unwrap().waiting);
    s.core.play_close(&film.session);
    s.core.delete_items(&[id], true, false).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn closing_or_deleting_ends_a_wait() {
    let s = set().await;
    for delete in [false, true] {
        let id = s.add("film.mkv", 200 * MIB, "&throttle=64K");
        let film = s.open(&id).await;
        let asked = s
            .http
            .get(&film.url)
            .header("range", format!("bytes={}-", 150 * MIB));
        let waits = tokio::spawn(async move { asked.send().await.unwrap().bytes().await });
        s.until("it waits", || {
            s.core.play_state(&film.session).unwrap().waiting
        })
        .await;
        if delete {
            s.core
                .delete_items(std::slice::from_ref(&id), true, false)
                .await
                .unwrap();
        } else {
            s.core.play_close(&film.session);
        }
        let end = tokio::time::timeout(Duration::from_secs(3), waits).await;
        assert!(
            end.expect("ends soon").unwrap().is_err(),
            "it isn't the film's end"
        );
        if delete {
            assert_eq!(
                s.core.play_state(&film.session).unwrap().status,
                PlayStatus::Gone
            );
            assert!(s.core.play_open(&id, None).await.is_err());
        } else {
            s.core.delete_items(&[id], true, false).await.unwrap();
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn without_ranges_only_what_is_there() {
    let s = set().await;
    let size = 8 * MIB;
    let id = s.add("film.mkv", size, "&throttle=1M&ranges=0");
    s.until("started", || {
        s.core.item(&id).unwrap().resumable == Some(false)
    })
    .await;
    let film = s.open(&id).await;
    assert!(!film.seekable);
    let r = s.get(&film, &format!("bytes={}-", size - 1000)).await;
    assert_eq!(r.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    let all = s.get(&film, "bytes=0-").await.bytes().await.unwrap();
    assert_eq!(sha256_hex(&all), expected_sha256(SEED, size));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn places_are_kept() {
    let s = set().await;
    let id = s.add("Film.mkv", MIB, "");
    s.done(&id).await;
    let place = async |at: u64| {
        let film = s.open(&id).await;
        s.core.play_place(&film.session, at, 100_000).unwrap();
        s.core.play_close(&film.session);
        s.open(&id).await.at_ms
    };
    assert_eq!(place(42_000).await, 42_000);
    assert_eq!(place(96_000).await, 0, "seen to its end");
    assert_eq!(place(7_000).await, 7_000);
    assert!(s.core.play_place("x", 1, 2).is_err());
    // Subtitles beside it, and only its own.
    let dl = s.core.item(&id).unwrap().save_dir;
    for name in [
        "Film.srt",
        "Film.tr.SRT",
        "Film.txt",
        "Film 2.srt",
        "Filmler.srt",
    ] {
        std::fs::write(Path::new(&dl).join(name), "1").unwrap();
    }
    let subs = s.open(&id).await.subtitles;
    let subs: Vec<_> = subs
        .iter()
        .map(|p| p.file_name().unwrap().to_str().unwrap())
        .collect();
    assert_eq!(subs, ["Film.srt", "Film.tr.SRT"]);
    drop(s.dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_is_there_can_be_watched_while_it_connects_again() {
    let s = set().await;
    let size = 48 * MIB;
    // The server thinks for two seconds before each answer.
    let id = s.add("film.mkv", size, "&throttle=2M&ttfb_ms=2000");
    let film = s.open(&id).await;
    let there = || s.core.play_state(&film.session).unwrap();
    s.until("something is there", || {
        there().ranges.first().is_some_and(|r| r.end > MIB)
    })
    .await;
    s.core.pause_items(std::slice::from_ref(&id));
    s.until("paused", || s.status(&id) == Status::Paused).await;
    s.core.start_items(std::slice::from_ref(&id));
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_millis(1200) {
        assert!(
            there().ranges.first().is_some_and(|r| r.end > MIB),
            "it is forgotten"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let r = s.get(&film, "bytes=0-99999").await;
    let begun = Instant::now();
    assert!(r.bytes().await.unwrap() == part(0, 100_000));
    assert!(begun.elapsed() < Duration::from_millis(500));
    s.core.play_close(&film.session);
    s.core.delete_items(&[id], true, false).await.unwrap();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn it_goes_on_while_the_finished_file_is_looked_at() {
    use std::os::unix::fs::PermissionsExt;
    let s = set().await;
    let scanner = s.dir.path().join("scanner.sh");
    std::fs::write(&scanner, "#!/bin/sh\nsleep 3\n").unwrap();
    std::fs::set_permissions(&scanner, PermissionsExt::from_mode(0o755)).unwrap();
    s.core
        .update_settings(&json!({"antivirus": {"enabled": true, "kind": "custom", "command": scanner, "args": "{file}"}}))
        .unwrap();
    let size = 6 * MIB;
    let id = s.add("film.mkv", size, "&throttle=1M");
    let film = s.open(&id).await;
    let whole = || s.core.item(&id).unwrap().downloaded == size;
    s.until("all is there", whole).await;
    s.until("it is being looked at", || {
        s.status(&id) == Status::Processing && s.core.play_state(&film.session).unwrap().speed == 0
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(s.status(&id), Status::Processing);
    let all = s.get(&film, "bytes=0-").await.bytes();
    let all = tokio::time::timeout(Duration::from_millis(1500), all).await;
    assert_eq!(
        sha256_hex(&all.expect("doesn't wait").unwrap()),
        expected_sha256(SEED, size)
    );
    let again = s
        .core
        .play_open(&id, None)
        .await
        .expect("can be opened too");
    assert!(again.seekable);
    s.done(&id).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn clearing_the_list_does_not_stop_a_film() {
    let s = set().await;
    for trash in [true, false] {
        s.core
            .update_settings(&json!({"general": {"useTrash": trash}}))
            .unwrap();
        let id = s.add("film.mkv", 2 * MIB, "");
        s.done(&id).await;
        let film = s.open(&id).await;
        let file = s.core.item(&id).unwrap().path();
        s.core.remove_completed().await.unwrap();
        assert!(s.core.item(&id).is_none_or(|i| i.trashed));
        assert_eq!(
            s.core.play_state(&film.session).unwrap().status,
            PlayStatus::Done
        );
        let r = s.get(&film, "bytes=1000-1999").await;
        assert!(r.bytes().await.unwrap() == part(1000, 2000));
        std::fs::remove_file(&file).unwrap();
        assert_eq!(
            s.core.play_state(&film.session).unwrap().status,
            PlayStatus::Gone
        );
    }
}

/// The film window asks for the state to know that it has to open the file anew.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn downloaded_again_it_is_opened_anew() {
    let s = set().await;
    for (size, more) in [(2 * MIB, ""), (64 * MIB, "&throttle=512K")] {
        let id = s.add("film.mkv", size, more);
        if more.is_empty() {
            s.done(&id).await;
        }
        let old = s.open(&id).await;
        s.core.redownload(&id).unwrap();
        s.until("the old one is gone", || {
            s.core.play_state(&old.session).unwrap().status == PlayStatus::Gone
        })
        .await;
        let new = s.open(&id).await;
        let r = s.get(&new, "bytes=1000-1999").await;
        assert!(r.bytes().await.unwrap() == part(1000, 2000));
        assert_ne!(
            s.core.play_state(&new.session).unwrap().status,
            PlayStatus::Gone
        );
        s.core.delete_items(&[id], true, true).await.unwrap();
    }
}

#[cfg(unix)]
fn script(path: &Path, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, format!("#!/bin/sh\n{text}\n")).unwrap();
    std::fs::set_permissions(path, PermissionsExt::from_mode(0o755)).unwrap();
}

/// An ffmpeg that takes two seconds and makes "together" of whatever it is given.
#[cfg(unix)]
fn stand_in_ffmpeg(s: &Set) -> std::path::PathBuf {
    let bin = s.dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let ffmpeg = "case \"$*\" in *-version*) echo ffmpeg version 7.1; exit 0;; *muxer=*) exit 0;; esac\nfor o; do :; done\nsleep 2\necho together > \"$o\"";
    script(&bin.join("ffmpeg"), ffmpeg);
    script(&bin.join("ffprobe"), "echo '{}'");
    s.core
        .update_settings(&json!({"video": {"ffmpegPath": bin.join("ffmpeg"), "autoUpdate": false}}))
        .unwrap();
    bin
}

#[cfg(unix)]
mod in_two_files {
    //! Videos whose picture and sound come separately, as from YouTube: the core downloads both
    //! and ffmpeg puts them together. yt-dlp and ffmpeg are played by scripts.

    use super::*;

    const PICTURE: u64 = 24 * MIB;
    const SOUND: u64 = 3 * MIB;

    /// `more` goes to the address of the picture.
    async fn video(s: &Set, more: &str) -> String {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../prism-video/tests/fixtures/youtube_bbb.json");
        let text = std::fs::read_to_string(fixture).unwrap();
        let mut page: serde_json::Value = serde_json::from_str(&text).unwrap();
        let formats = page["formats"].as_array_mut().unwrap();
        formats.retain(|f| f["format_id"] == "136" || f["format_id"] == "140");
        for f in formats {
            let sound = f["format_id"] == "140";
            let (size, seed) = if sound {
                (SOUND, SEED + 1)
            } else {
                (PICTURE, SEED)
            };
            let more = if sound { "&throttle=256K" } else { more };
            f["url"] = json!(
                s.server
                    .url(&format!("/file/f?size={size}&seed={seed}{more}"))
            );
            f["filesize"] = json!(size);
        }
        for left in ["thumbnail", "thumbnails", "subtitles", "automatic_captions"] {
            page[left] = serde_json::Value::Null;
        }
        let bin = stand_in_ffmpeg(s);
        std::fs::write(bin.join("page.json"), page.to_string()).unwrap();
        let ytdlp = "[ \"$1\" = --version ] && echo 2026.10.10 && exit 0\nsleep 1\ncat \"$(dirname \"$0\")/page.json\"";
        script(&bin.join("yt-dlp"), ytdlp);
        let tools = s.dir.path().join("data/tools");
        std::fs::create_dir_all(&tools).unwrap();
        std::fs::write(tools.join("deno"), "").unwrap();
        s.core
            .update_settings(&json!({"video": {"ytdlpPath": bin.join("yt-dlp")}}))
            .unwrap();
        let asked = json!({
            "pageUrl": "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
            "title": "Bunny",
            "choice": {"id": "v720p60", "kind": "video", "label": "720p", "subLabel": "", "container": "mp4", "height": 720},
            "options": {"container": "mp4"},
            "mode": {"type": "now"},
        });
        let added = s.core.confirm_video(serde_json::from_value(asked).unwrap());
        added.unwrap()[0].id.clone()
    }

    async fn sound(s: &Set, film: &Film, range: &str) -> reqwest::Response {
        let r = s.http.get(film.sound.as_ref().unwrap());
        r.header("range", range).send().await.unwrap()
    }

    fn of(seed: u64, from: u64, to: u64) -> Vec<u8> {
        expected_bytes(seed, from..to)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn both_are_waited_for_and_go_on_after_the_end() {
        let s = set().await;
        let id = video(&s, "&throttle=512K").await;
        let early = s.core.play_open(&id, None).await.unwrap_err().to_string();
        assert_eq!(early, "play-early");
        let film = s.open(&id).await;
        assert!(film.seekable && film.size == Some(PICTURE + SOUND));
        let item = s.core.item(&id).unwrap();
        let noted = &item.request.as_ref().unwrap()["watch"]["apart"];
        assert_eq!(noted.as_array().unwrap().len(), 2, "{noted}");
        // A jump: each file is asked for its own place, and gives it before its turn.
        let (at, by) = (PICTURE * 4 / 5 + 123, SOUND * 4 / 5 + 45);
        let (range, other) = (
            format!("bytes={at}-{}", at + 99_999),
            format!("bytes={by}-{}", by + 9_999),
        );
        let begun = Instant::now();
        let (a, b) = tokio::join!(s.get(&film, &range), sound(&s, &film, &other));
        assert!(a.bytes().await.unwrap() == of(SEED, at, at + 100_000));
        assert!(b.bytes().await.unwrap() == of(SEED + 1, by, by + 10_000));
        assert!(
            begun.elapsed() < Duration::from_secs(3),
            "{:?}",
            begun.elapsed()
        );
        let now = s.core.play_state(&film.session).unwrap();
        assert_eq!(now.status, PlayStatus::Downloading);
        assert_eq!(now.size, Some(PICTURE + SOUND));
        assert!(!now.ranges.is_empty() && now.speed > 0);
        // To the last byte, while the two are put together and their folder goes.
        let (a, b) = tokio::join!(s.get(&film, "bytes=0-"), sound(&s, &film, "bytes=0-"));
        let (a, b) = tokio::join!(a.bytes(), b.bytes());
        assert!(a.unwrap() == of(SEED, 0, PICTURE) && b.unwrap() == of(SEED + 1, 0, SOUND));
        let state = || s.core.play_state(&film.session).unwrap().status;
        assert_eq!(state(), PlayStatus::Done);
        s.done(&id).await;
        let item = s.core.item(&id).unwrap();
        assert_eq!(std::fs::read_to_string(item.path()).unwrap(), "together\n");
        let left: Vec<_> = std::fs::read_dir(&item.save_dir).unwrap().collect();
        assert_eq!(left.len(), 1, "{left:?}");
        assert_eq!(state(), PlayStatus::Done);
        let a = s.get(&film, "bytes=1000-1999").await;
        assert!(a.bytes().await.unwrap() == of(SEED, 1000, 2000));
        // From now on it is one file.
        let film = s.open(&id).await;
        assert!(film.sound.is_none() && film.size == Some(9));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn paused_it_is_opened_and_goes_on() {
        let s = set().await;
        let id = video(&s, "&throttle=256K").await;
        let film = s.open(&id).await;
        let sound_is_there = || {
            let now = s.core.play_state(&film.session).unwrap();
            now.ranges.first().is_some_and(|r| r.end > MIB)
        };
        s.until("something can be watched", sound_is_there).await;
        s.core.play_close(&film.session);
        s.core.pause_items(std::slice::from_ref(&id));
        s.until("paused", || s.status(&id) == Status::Paused).await;
        let film = s.open(&id).await;
        let now = s.core.play_state(&film.session).unwrap();
        assert_eq!(now.status, PlayStatus::Paused);
        assert!(
            film.seekable && now.ranges.first().is_some_and(|r| r.end > MIB / 2),
            "{now:?}"
        );
        let (a, b) = tokio::join!(
            s.get(&film, "bytes=0-399999"),
            sound(&s, &film, "bytes=0-99999")
        );
        assert!(a.bytes().await.unwrap() == of(SEED, 0, 400_000));
        assert!(b.bytes().await.unwrap() == of(SEED + 1, 0, 100_000));
        // What isn't there waits; a jump away ends that at once, and only here.
        let rest = |url: &str| {
            s.http
                .get(url)
                .header("range", format!("bytes={}-", PICTURE - 500))
        };
        let stuck = tokio::spawn(rest(&film.url).send());
        let stuck = stuck.await.unwrap().unwrap();
        s.until("it waits", || {
            s.core.play_state(&film.session).unwrap().waiting
        })
        .await;
        s.core.play_cut(&film.session);
        let end = tokio::time::timeout(Duration::from_secs(1), stuck.bytes()).await;
        assert!(end.expect("ends at once").is_err());
        assert_eq!(
            rest(&film.url).send().await.unwrap().status(),
            StatusCode::NOT_FOUND
        );
        s.core.play_place(&film.session, 5_000, 100_000).unwrap();
        let film = s.open(&id).await;
        assert_eq!(film.at_ms, 5_000);
        s.core.start_items(std::slice::from_ref(&id));
        let rest = rest(&film.url).send().await.unwrap().bytes();
        let rest = tokio::time::timeout(Duration::from_secs(12), rest).await;
        assert!(rest.expect("goes on").unwrap() == of(SEED, PICTURE - 500, PICTURE));
        s.core.delete_items(&[id], true, false).await.unwrap();
        let gone = || s.core.play_state(&film.session).unwrap().status == PlayStatus::Gone;
        s.until("gone", gone).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn when_ytdlp_does_it_itself_there_is_nothing_to_watch() {
        let s = set().await;
        let id = video(&s, "&throttle=512K").await;
        let film = s.open(&id).await;
        s.core
            .update_settings(&json!({"video": {"accelerate": false}}))
            .unwrap();
        s.core.pause_items(std::slice::from_ref(&id));
        s.until("paused", || s.status(&id) == Status::Paused).await;
        s.core.start_items(std::slice::from_ref(&id));
        let noted = || {
            s.core
                .item(&id)
                .unwrap()
                .request
                .unwrap()
                .get("watch")
                .is_some()
        };
        s.until("the other way", || !noted()).await;
        assert_eq!(
            s.core.play_state(&film.session).unwrap().status,
            PlayStatus::Gone
        );
        let why = s.core.play_open(&id, None).await.unwrap_err().to_string();
        assert_eq!(why, "play-kind");
    }
}

#[cfg(unix)]
mod streams {
    //! HLS with a sound of its own; DASH goes the same way.

    use super::*;
    use prism_testserver::HlsFixture;

    fn fixture() -> HlsFixture {
        let mut f = HlsFixture::synthetic(1, 60, 100_000, 5);
        f.audio = Some((0..60).map(|i| vec![i as u8; 10_000 + i].into()).collect());
        f
    }

    /// 6.6 MB at 1 MB/s, two minutes of film.
    async fn stream() -> (Set, HlsFixture, String) {
        let config = ServerConfig {
            hls: Some(fixture()),
            ..Default::default()
        };
        let s = set_with(config).await;
        stand_in_ffmpeg(&s);
        s.core
            .update_settings(
                &json!({"downloads": {"speedLimiterEnabled": true, "speedLimit": 1_000_000}}),
            )
            .unwrap();
        let item = NewItem {
            url: s.server.url("/hls/master.m3u8"),
            ..Default::default()
        };
        let id = s.core.add_items(vec![item], StartMode::Now).unwrap()[0]
            .id
            .clone();
        (s, fixture(), id)
    }

    async fn ask(s: &Set, film: &Film, what: &str) -> reqwest::Response {
        let url = film.url.replace("film.m3u8", what);
        s.http.get(url).send().await.unwrap()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn its_segments_are_waited_for_and_go_on_after_the_end() {
        let (s, f, id) = stream().await;
        let film = s.open(&id).await;
        assert!(film.seekable && film.sound.is_none() && film.url.ends_with("/film.m3u8"));
        let noted = s.core.item(&id).unwrap().request.unwrap();
        assert_eq!(noted["watch"], "stream");
        let list = ask(&s, &film, "film.m3u8").await.text().await.unwrap();
        assert!(
            list.contains("URI=\"1.m3u8\"") && list.contains("\n0.m3u8"),
            "{list}"
        );
        let track = ask(&s, &film, "1.m3u8").await.text().await.unwrap();
        assert!(
            track.contains("#EXTINF:2.000000,\n1/59.seg\n#EXT-X-ENDLIST"),
            "{track}"
        );
        for wrong in ["2.m3u8", "x", "0/60.seg", "2/0.seg", "0/1", "0/../../x"] {
            assert_eq!(
                ask(&s, &film, wrong).await.status(),
                StatusCode::NOT_FOUND,
                "{wrong}"
            );
        }
        // A jump: five seconds early for the picture, and more for the sound.
        let begun = Instant::now();
        for (what, is) in [
            ("1/50.seg", f.audio.as_ref().unwrap()[50].clone()),
            ("0/50.seg", f.variants[0].segments[50].clone()),
            ("0/51.seg", f.variants[0].segments[51].clone()),
        ] {
            assert_eq!(
                ask(&s, &film, what).await.bytes().await.unwrap(),
                is,
                "{what}"
            );
        }
        assert!(
            begun.elapsed() < Duration::from_secs(3),
            "{:?}",
            begun.elapsed()
        );
        let now = s.core.play_state(&film.session).unwrap();
        assert_eq!(
            (now.status, now.size),
            (PlayStatus::Downloading, Some(120_000))
        );
        assert!(
            now.ranges.iter().any(|r| r.contains(&101_000)),
            "{:?}",
            now.ranges
        );
        assert!(
            !now.ranges.iter().any(|r| r.contains(&80_000)),
            "{:?}",
            now.ranges
        );
        // Through the end: it is put together, and its folder goes.
        s.done(&id).await;
        let item = s.core.item(&id).unwrap();
        assert_eq!(std::fs::read_to_string(item.path()).unwrap(), "together\n");
        assert_eq!(std::fs::read_dir(&item.save_dir).unwrap().count(), 1);
        let now = s.core.play_state(&film.session).unwrap();
        assert_eq!(now.status, PlayStatus::Done);
        let is = &f.variants[0].segments[33];
        assert_eq!(&ask(&s, &film, "0/33.seg").await.bytes().await.unwrap(), is);
        s.core.play_close(&film.session);
        assert_eq!(
            ask(&s, &film, "0/33.seg").await.status(),
            StatusCode::NOT_FOUND
        );
        // From now on it is one file.
        assert!(!s.open(&id).await.url.ends_with(".m3u8"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn paused_it_is_opened_and_goes_on() {
        let (s, f, id) = stream().await;
        s.until("its beginning is there", || {
            let details = s.core.item_details(&id).unwrap();
            details.segments.first().is_some_and(|x| x.state == "done")
        })
        .await;
        s.core.pause_items(std::slice::from_ref(&id));
        s.until("paused", || s.status(&id) == Status::Paused).await;
        let film = s.open(&id).await;
        let first = ask(&s, &film, "0/0.seg").await.bytes().await.unwrap();
        assert_eq!(first, f.variants[0].segments[0]);
        let now = s.core.play_state(&film.session).unwrap();
        assert_eq!(now.status, PlayStatus::Paused);
        assert_eq!(now.size, Some(120_000));
        // One that isn't there waits through the pause.
        let url = film.url.replace("film.m3u8", "0/40.seg");
        let rest = tokio::spawn(s.http.get(url).send());
        s.until("it waits", || {
            s.core.play_state(&film.session).unwrap().waiting
        })
        .await;
        s.core.start_items(std::slice::from_ref(&id));
        let rest = tokio::time::timeout(Duration::from_secs(4), rest).await;
        let rest = rest.expect("asked for again after the pause").unwrap();
        assert_eq!(
            rest.unwrap().bytes().await.unwrap(),
            f.variants[0].segments[40]
        );
        // Deleted, the wait ends.
        let url = film.url.replace("film.m3u8", "0/59.seg");
        s.core.pause_items(std::slice::from_ref(&id));
        s.until("paused", || s.status(&id) == Status::Paused).await;
        let rest = tokio::spawn(s.http.get(url).send());
        tokio::time::sleep(Duration::from_millis(300)).await;
        s.core.delete_items(&[id], true, false).await.unwrap();
        let rest = tokio::time::timeout(Duration::from_secs(2), rest).await;
        let rest = rest.expect("ends").unwrap().unwrap();
        assert_eq!(rest.status(), StatusCode::NOT_FOUND);
        let now = s.core.play_state(&film.session).unwrap();
        assert_eq!(now.status, PlayStatus::Gone);
    }
}
