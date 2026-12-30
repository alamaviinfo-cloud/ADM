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
        server: TestServer::start(ServerConfig::default()).await.unwrap(),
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
            match self.core.play_open(id).await {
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
    let now = s.core.play_state(&film.session).unwrap();
    assert_eq!(now.status, PlayStatus::Downloading);
    assert!(now.ranges.iter().any(|r| r.contains(&at)) && now.ranges.len() > 1);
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
            assert!(s.core.play_open(&id).await.is_err());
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
    let again = s.core.play_open(&id).await.expect("can be opened too");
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
