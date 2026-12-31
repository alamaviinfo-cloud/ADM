//! Watching with the real player: `adm-player` and VLC's engine against downloads that come
//! slowly. Everything is made on the spot; it needs
//! `ADM_PLAYER` (…/ADM Film.app/Contents/MacOS/adm-player), `ADM_VLC_DIR` (VLC's `lib` and
//! `plugins`) and `ADM_FFMPEG` (with `ffprobe` beside it), and opens a window that takes no
//! keyboard: `cargo test -p prism-core --test play_real -- --ignored --test-threads=1`.
#![cfg(target_os = "macos")]

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use prism_core::manager::{Core, CoreOptions, NewItem, StartMode};
use prism_core::model::Status;
use prism_core::play::{Film, PlayStatus};
use prism_testserver::{ServerConfig, TestServer};
use serde_json::{Value, json};

/// The sample film's length.
const SECS: u64 = 180;

fn need(name: &str) -> PathBuf {
    let v = std::env::var_os(name).unwrap_or_else(|| panic!("{name} is needed"));
    PathBuf::from(v)
}

fn ffmpeg(dir: &Path, args: &str) {
    let done = Command::new(need("ADM_FFMPEG"))
        .args("-hide_banner -loglevel error -nostdin -y".split(' '))
        .args(args.split(' '))
        .current_dir(dir)
        .status();
    assert!(done.unwrap().success(), "{args}");
}

/// A film window, and what it says of itself four times a second.
struct Player {
    child: Child,
    to: ChildStdin,
    last: Arc<Mutex<Value>>,
    said: Arc<Mutex<Vec<Value>>>,
}

impl Player {
    fn open(film: &Film) -> Self {
        let mut child = Command::new(need("ADM_PLAYER"))
            .arg("--engine")
            .arg(need("ADM_VLC_DIR"))
            .arg("--loud")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let last = Arc::new(Mutex::new(Value::Null));
        let said = Arc::new(Mutex::new(Vec::new()));
        let err = BufReader::new(child.stderr.take().unwrap());
        let out = BufReader::new(child.stdout.take().unwrap());
        let (now, all) = (last.clone(), said.clone());
        std::thread::spawn(move || {
            for line in err.lines().map_while(Result::ok) {
                let state = line
                    .split(" seen ")
                    .next()
                    .map(serde_json::from_str::<Value>);
                match state {
                    Some(Ok(v)) => *now.lock().unwrap() = v["vlc"].clone(),
                    _ => eprintln!("player: {line}"),
                }
            }
        });
        std::thread::spawn(move || {
            for line in out.lines().map_while(Result::ok) {
                all.lock()
                    .unwrap()
                    .extend(serde_json::from_str::<Value>(&line));
            }
        });
        let to = child.stdin.take().unwrap();
        let mut p = Self {
            child,
            to,
            last,
            said,
        };
        p.tell(json!({"press": {"do": "mute", "on": true}}));
        p.show(film, film.at_ms);
        p
    }

    fn tell(&mut self, what: Value) {
        writeln!(self.to, "{what}").unwrap();
    }

    fn show(&mut self, film: &Film, at_ms: u64) {
        self.tell(json!({"open": {
            "session": film.session, "url": film.url, "sound": film.sound, "title": film.title,
            "atMs": at_ms, "subtitles": [], "page": {},
        }}));
    }

    fn seek(&mut self, ms: u64) {
        self.tell(json!({"press": {"do": "seek", "ms": ms}}));
    }

    fn time(&self) -> u64 {
        self.last.lock().unwrap()["time"].as_u64().unwrap_or(0)
    }

    /// The film runs, with a picture, from about this place on. Gives how long that took.
    async fn runs_at(&self, core: &Core, film: &Film, ms: u64, most: u64) -> Duration {
        let begun = Instant::now();
        let mut moved = 0;
        let mut before = 0;
        while moved < 4 {
            let now = self.last.lock().unwrap().clone();
            let state = core.play_state(&film.session);
            assert!(
                begun.elapsed().as_secs() < most,
                "not at {ms}: {now}, {state:?}"
            );
            let time = now["time"].as_u64().unwrap_or(0);
            let here = time + 8_000 > ms && time < ms + 15_000;
            // A jump is told as if it were done already: only several steps in a row count.
            if now["shows"] == true && now["state"] == "playing" && here && time > before {
                moved += 1;
            }
            before = time;
            tokio::time::sleep(Duration::from_millis(230)).await;
        }
        let now = self.last.lock().unwrap().clone();
        let length = now["length"].as_u64().unwrap_or(0);
        assert!(length.abs_diff(SECS * 1000) < 3_000, "{now}");
        assert!(
            now["audioId"].as_i64().unwrap_or(-1) >= 0,
            "it is silent: {now}"
        );
        begun.elapsed()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Set {
    core: Core,
    server: TestServer,
    dir: tempfile::TempDir,
}

/// `limit`: bytes a second; the film itself takes about 350 000.
async fn set(limit: u64) -> Set {
    let dir = tempfile::tempdir().unwrap();
    let made = dir.path().join("made");
    std::fs::create_dir_all(&made).unwrap();
    ffmpeg(
        &made,
        &format!(
            "-f lavfi -i testsrc2=s=640x360:r=25:d={SECS} -f lavfi -i sine=f=440:b=4:d={SECS} -c:v h264_videotoolbox -b:v 2500k -g 50 -pix_fmt yuv420p -af volume=0.001 -c:a aac -b:a 128k whole.mp4"
        ),
    );
    let core = Core::start(CoreOptions {
        data_dir: dir.path().join("data"),
        ipc: false,
        clipboard: false,
    })
    .await
    .unwrap();
    core.update_settings(&json!({
        "downloads": {"defaultDir": dir.path().join("dl"), "useCategoryFolders": false,
                      "speedLimiterEnabled": true, "speedLimit": limit},
        "antivirus": {"enabled": false},
        "video": {"ffmpegPath": need("ADM_FFMPEG"), "autoUpdate": false},
    }))
    .unwrap();
    let server = TestServer::start(ServerConfig::default()).await.unwrap();
    Set { core, server, dir }
}

impl Set {
    fn made(&self) -> PathBuf {
        self.dir.path().join("made")
    }

    /// Everything made, on the server.
    fn serve(&self) {
        for e in std::fs::read_dir(self.made()).unwrap().flatten() {
            let name = e.file_name().into_string().unwrap();
            let data = std::fs::read(e.path()).unwrap();
            self.server
                .put_blob(&name, data, "application/octet-stream");
        }
    }

    async fn opened(&self, id: &str) -> Film {
        let begun = Instant::now();
        loop {
            match self.core.play_open(id, None).await {
                Ok(f) => return f,
                Err(e) => assert!(begun.elapsed() < Duration::from_secs(20), "{e}"),
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// Watches from the start, far ahead and back, away from a paused place, and on after the
    /// download's end; then the finished file has to be the film.
    async fn watch(&self, id: &str) {
        let film = self.opened(id).await;
        let mut player = Player::open(&film);
        let core = &self.core;
        let took = player.runs_at(core, &film, 0, 60).await;
        eprintln!("first picture and running after {took:.1?}");
        for at in [120_000, 20_000, 150_000] {
            player.seek(at);
            let took = player.runs_at(core, &film, at, 30).await;
            eprintln!("runs at {} s after {took:.1?}", at / 1000);
        }
        let state = core.play_state(&film.session).unwrap();
        assert_eq!(
            state.status,
            PlayStatus::Downloading,
            "too fast to prove anything"
        );
        eprintln!("there: {:?} of {:?}", state.ranges, state.size);

        // Paused and at a place that isn't there: a jump away opens it anew.
        core.pause_items(&[id.to_string()]);
        while core.item(id).unwrap().status != Status::Paused {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let size = state.size.unwrap();
        let there = |ms: u64| {
            let at = ms * size / (SECS * 1000);
            state.ranges.iter().any(|r| r.contains(&at))
        };
        let missing = (30..SECS).map(|s| s * 1000).find(|ms| !there(*ms)).unwrap();
        player.seek(missing + 4_000);
        let begun = Instant::now();
        while !core.play_state(&film.session).unwrap().waiting {
            assert!(begun.elapsed() < Duration::from_secs(20), "it doesn't wait");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        player.tell(json!({"adm": core.play_state(&film.session)}));
        tokio::time::sleep(Duration::from_millis(1500)).await;
        player.seek(2_000);
        tokio::time::sleep(Duration::from_millis(400)).await;
        let said = player.said.lock().unwrap().clone();
        assert!(said.contains(&json!({"anew": {"atMs": 2000}})), "{said:?}");
        core.play_cut(&film.session);
        let again = self.opened(id).await;
        player.show(&again, 2_000);
        let took = player.runs_at(core, &again, 2_000, 15).await;
        eprintln!("out of a paused place after {took:.1?}");

        // On to the end of the download while it plays.
        core.start_items(&[id.to_string()]);
        core.update_settings(&json!({"downloads": {"speedLimiterEnabled": false}}))
            .unwrap();
        let begun = Instant::now();
        while core.item(id).unwrap().status != Status::Completed {
            let item = core.item(id).unwrap();
            assert!(begun.elapsed() < Duration::from_secs(60), "{item:?}");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(
            core.play_state(&again.session).unwrap().status,
            PlayStatus::Done
        );
        player.seek(100_000);
        let took = player.runs_at(core, &again, 100_000, 15).await;
        eprintln!(
            "runs on after the end, {took:.1?}, at {} s",
            player.time() / 1000
        );
        // Killed, it takes nothing with it; and whoever watches again gets the finished file.
        drop(player);
        core.play_close(&again.session);
        let finished = self.opened(id).await;
        assert!(finished.sound.is_none() && !finished.url.ends_with("m3u8"));
        let player = Player::open(&finished);
        player.runs_at(core, &finished, 0, 20).await;

        let item = core.item(id).unwrap();
        let probe = need("ADM_FFMPEG").with_file_name("ffprobe");
        let out = Command::new(probe)
            .args("-v error -show_entries format=duration:stream=codec_type,nb_read_packets -count_packets -of json".split(' '))
            .arg(item.path())
            .output()
            .unwrap();
        let is: Value = serde_json::from_slice(&out.stdout).unwrap();
        eprintln!("the file: {is}");
        let streams = is["streams"].as_array().unwrap();
        assert_eq!(streams.len(), 2);
        let pictures = streams.iter().find(|s| s["codec_type"] == "video").unwrap();
        assert_eq!(pictures["nb_read_packets"], (SECS * 25).to_string());
        let left = std::fs::read_dir(&item.save_dir).unwrap().count();
        assert_eq!(left, 1, "something was left behind");
    }

    fn add(&self, name: &str) -> String {
        let item = NewItem {
            url: self.server.url(&format!("/blob/{name}")),
            ..Default::default()
        };
        self.core.add_items(vec![item], StartMode::Now).unwrap()[0]
            .id
            .clone()
    }

    /// As from YouTube; a script answers for yt-dlp.
    fn video(&self, picture: &str, sound: &str, container: &str) -> String {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../prism-video/tests/fixtures/youtube_bbb.json");
        let mut page: Value =
            serde_json::from_str(&std::fs::read_to_string(fixture).unwrap()).unwrap();
        let ids = if container == "webm" {
            ["247", "251"]
        } else {
            ["136", "140"]
        };
        let formats = page["formats"].as_array_mut().unwrap();
        formats.retain(|f| ids.contains(&f["format_id"].as_str().unwrap()));
        assert_eq!(formats.len(), 2);
        for f in formats {
            let name = if f["format_id"] == ids[1] {
                sound
            } else {
                picture
            };
            f["url"] = json!(self.server.url(&format!("/blob/{name}")));
            f["filesize"] = json!(std::fs::metadata(self.made().join(name)).unwrap().len());
        }
        page["duration"] = json!(SECS);
        for left in [
            "thumbnail",
            "thumbnails",
            "subtitles",
            "automatic_captions",
            "chapters",
        ] {
            page[left] = Value::Null;
        }
        let bin = self.dir.path().join("bin");
        let tools = self.dir.path().join("data/tools");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&tools).unwrap();
        std::fs::write(tools.join("deno"), "").unwrap();
        std::fs::write(bin.join("page.json"), page.to_string()).unwrap();
        let ytdlp = bin.join("yt-dlp");
        std::fs::write(&ytdlp, "#!/bin/sh\n[ \"$1\" = --version ] && echo 2026.10.10 && exit 0\ncat \"$(dirname \"$0\")/page.json\"\n").unwrap();
        std::fs::set_permissions(&ytdlp, PermissionsExt::from_mode(0o755)).unwrap();
        self.core
            .update_settings(&json!({"video": {"ytdlpPath": ytdlp}}))
            .unwrap();
        let asked = json!({
            "pageUrl": "https://www.youtube.com/watch?v=aqz-KE-bpKQ", "title": "Bunny",
            "choice": {"id": "v720p60", "kind": "video", "label": "720p", "subLabel": "", "container": container, "height": 720},
            "options": {"container": container}, "mode": {"type": "now"},
        });
        let added = self
            .core
            .confirm_video(serde_json::from_value(asked).unwrap());
        added.unwrap()[0].id.clone()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the player: ADM_PLAYER, ADM_VLC_DIR, ADM_FFMPEG"]
async fn a_picture_and_a_sound_in_two_files() {
    let s = set(1_500_000).await;
    // As YouTube cuts them, with an index at the beginning.
    ffmpeg(
        &s.made(),
        "-i whole.mp4 -map 0:v -c copy -movflags +frag_keyframe+empty_moov+default_base_moof+global_sidx v.mp4",
    );
    ffmpeg(
        &s.made(),
        "-i whole.mp4 -map 0:a -c copy -movflags +empty_moov+default_base_moof+global_sidx -frag_duration 5000000 a.m4a",
    );
    s.serve();
    let id = s.video("v.mp4", "a.m4a", "mp4");
    s.watch(&id).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the player: ADM_PLAYER, ADM_VLC_DIR, ADM_FFMPEG"]
async fn a_stream_with_the_sound_in_it() {
    let s = set(1_500_000).await;
    ffmpeg(
        &s.made(),
        "-i whole.mp4 -c copy -f hls -hls_time 6 -hls_playlist_type vod -hls_segment_filename s%03d.ts film.m3u8",
    );
    s.serve();
    let id = s.add("film.m3u8");
    s.watch(&id).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the player: ADM_PLAYER, ADM_VLC_DIR, ADM_FFMPEG"]
async fn a_stream_with_a_sound_of_its_own() {
    let s = set(1_500_000).await;
    ffmpeg(
        &s.made(),
        "-i whole.mp4 -map 0:v -c copy -f hls -hls_time 6 -hls_playlist_type vod -hls_segment_type fmp4 -hls_fmp4_init_filename vi.mp4 -hls_segment_filename v%03d.m4s v.m3u8",
    );
    ffmpeg(
        &s.made(),
        "-i whole.mp4 -map 0:a -c copy -f hls -hls_time 6 -hls_playlist_type vod -hls_segment_type fmp4 -hls_fmp4_init_filename ai.mp4 -hls_segment_filename a%03d.m4s a.m3u8",
    );
    let list = "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"a\",DEFAULT=YES,URI=\"a.m3u8\"\n#EXT-X-STREAM-INF:BANDWIDTH=2700000,AUDIO=\"a\"\nv.m3u8\n";
    std::fs::write(s.made().join("film.m3u8"), list).unwrap();
    s.serve();
    let id = s.add("film.m3u8");
    s.watch(&id).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the player: ADM_PLAYER, ADM_VLC_DIR, ADM_FFMPEG"]
async fn a_dash_stream() {
    let s = set(1_500_000).await;
    ffmpeg(
        &s.made(),
        "-i whole.mp4 -c copy -f dash -seg_duration 6 film.mpd",
    );
    s.serve();
    let id = s.add("film.mpd");
    s.watch(&id).await;
}
