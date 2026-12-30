//! What the browser extension's drop and window ask the app for: the running downloads, whether
//! an address is in the list, pause/resume/show in folder, and starting what was picked on the
//! page (now, at night, as a ZIP).

use prism_core::events::CoreEvent;
use prism_core::ipc::IpcHandler;
use prism_core::manager::{Core, CoreOptions, NIGHT_QUEUE};
use prism_core::model::Status;
use prism_testserver::{ServerConfig, TestServer};
use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;

/// "Ask before downloading" stays on: what was picked on the page must not ask again.
async fn core_in(dir: &Path) -> Core {
    let core = Core::start(CoreOptions {
        data_dir: dir.join("data"),
        ipc: false,
        clipboard: false,
    })
    .await
    .unwrap();
    core.update_settings(&json!({
        "downloads": {"defaultDir": dir.join("dl"), "useCategoryFolders": false},
        "general": {"showCaptureDialog": true},
        "antivirus": {"enabled": false},
    }))
    .unwrap();
    core
}

async fn until(what: &str, mut f: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(30), async {
        while !f() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out: {what}"));
}

async fn known(core: &Core, url: &str) -> Value {
    core.handle(json!({"type": "known", "urls": [url]})).await["known"][url].clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_window_lists_and_controls_running_downloads() {
    let server = TestServer::start(ServerConfig::default()).await.unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let core = core_in(tmp.path()).await;
    let url = server.url("/file/slow.zip?size=8000000&seed=3&throttle=400K");
    assert!(known(&core, &url).await.is_null());
    let r = core
        .handle(
            json!({"type": "batch", "title": "Page", "kind": "media", "start": "now",
            "pageUrl": "https://example.com/", "items": [{"url": url}]}),
        )
        .await;
    assert_eq!(r["count"], 1, "{r}");

    let id = known(&core, &url).await["id"].as_str().unwrap().to_string();
    until("some of it here", || {
        core.item(&id).unwrap().status == Status::Downloading
    })
    .await;
    let list = core.handle(json!({"type": "downloads"})).await;
    assert_eq!(list["total"], 1);
    let d = &list["downloads"][0];
    assert_eq!(d["id"], id);
    assert_eq!(d["status"], "downloading");
    // Names and numbers only.
    for secret in ["url", "path", "folder"] {
        assert!(d.get(secret).is_none(), "{secret} left the app");
    }

    let act = |action: &str| {
        core.handle(json!({"type": "downloadAction", "downloadId": id, "action": action}))
    };
    assert_eq!(act("pause").await["ok"], true);
    until("paused", || {
        core.item(&id).unwrap().status == Status::Paused
    })
    .await;
    let list = core.handle(json!({"type": "downloads"})).await;
    assert_eq!(list["downloads"][0]["status"], "paused");
    assert_eq!(list["speed"], 0);
    assert_eq!(act("resume").await["ok"], true);
    until("running again", || {
        core.item(&id).unwrap().status == Status::Downloading
    })
    .await;

    let mut rx = core.subscribe();
    assert_eq!(act("reveal").await["ok"], true);
    let shown = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(CoreEvent::Reveal { id }) = rx.recv().await {
                return id;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(shown, id);

    // Nothing else can be asked for, and only for a download in the list.
    assert_eq!(act("remove").await["ok"], false);
    let gone = core
        .handle(json!({"type": "downloadAction", "downloadId": "nope", "action": "pause"}))
        .await;
    assert_eq!(gone["ok"], false);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn picked_pictures_become_one_zip() {
    let server = TestServer::start(ServerConfig::default()).await.unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let core = core_in(tmp.path()).await;
    let items: Vec<Value> = (1..=3)
        .map(|i| json!({"url": server.url(&format!("/file/p{i}.jpg?size=20000&seed={i}")), "kind": "image"}))
        .collect();
    let r = core
        .handle(
            json!({"type": "batch", "title": "Sahil: yaz/2026", "kind": "images",
            "start": "now", "zip": true, "pageUrl": "https://example.com/", "items": items}),
        )
        .await;
    assert_eq!(r["count"], 3, "{r}");
    until("the ZIP", || {
        core.media_jobs()
            .iter()
            .any(|j| j.output.as_ref().is_some_and(|p| p.exists()) && j.finished_at.is_some())
    })
    .await;
    let out = core.media_jobs()[0].output.clone().unwrap();
    let zip = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
    assert_eq!(zip.len(), 3);
    // Named after the page, beside the folder that keeps the files, inside the downloads folder.
    assert!(out.starts_with(tmp.path().join("dl")), "{out:?}");
    let name = out.file_stem().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with("Sahil"), "{name}");
    assert_eq!(
        std::fs::read_dir(out.with_file_name(&name))
            .unwrap()
            .count(),
        3
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn at_night_waits_in_a_scheduled_queue() {
    let tmp = tempfile::tempdir().unwrap();
    let core = core_in(tmp.path()).await;
    for name in ["a", "b"] {
        let r = core
            .handle(
                json!({"type": "batch", "title": "t", "kind": "media", "start": "night",
                "items": [{"url": format!("https://example.com/{name}.zip")}]}),
            )
            .await;
        assert_eq!(r["count"], 1, "{r}");
    }
    let night: Vec<_> = core
        .queues()
        .into_iter()
        .filter(|q| q.id == NIGHT_QUEUE)
        .collect();
    assert_eq!(night.len(), 1, "one night queue, however often it's used");
    assert!(night[0].schedule.enabled && !night[0].running);
    let item = known(&core, "https://example.com/a.zip").await;
    let item = core.item(item["id"].as_str().unwrap()).unwrap();
    assert_eq!(item.queue_id.as_deref(), Some(NIGHT_QUEUE));
    assert!(!item.status.is_active());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_part_and_subtitles_go_with_the_video() {
    let tmp = tempfile::tempdir().unwrap();
    let core = core_in(tmp.path()).await;
    let page = "https://video.example/watch/1";
    let r = core
        .handle(
            json!({"type": "video", "pageUrl": page, "title": "Dağ", "formatId": "best",
            "part": {"start": 12, "end": 42.5}, "subtitles": true, "lang": "tr", "start": "night"}),
        )
        .await;
    assert_eq!(r["accepted"], true, "{r}");
    let item = core.item(r["downloadId"].as_str().unwrap()).unwrap();
    let part = item.media.as_ref().unwrap().section.unwrap();
    assert_eq!((part.start, part.end), (12.0, 42.5));
    // A piece isn't the video: the drop must not say "you already have this".
    assert_eq!(known(&core, page).await["part"], true);
    let spec = item.request.as_ref().unwrap();
    assert_eq!(spec["options"]["writeSubtitles"], true);
    assert_eq!(spec["options"]["subLangs"][0], "tr");

    let r = core
        .handle(json!({"type": "video", "pageUrl": page, "title": "Dağ", "formatId": "audio", "start": "night"}))
        .await;
    let item = core.item(r["downloadId"].as_str().unwrap()).unwrap();
    assert!(item.file_name.ends_with(".mp3"), "{}", item.file_name);
}

/// A site that refuses ADM: the extension is told when, so the user's browser gets the file. A
/// file that isn't there, or came, is no refusal.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_pick_is_told_with_its_time() {
    let server = TestServer::start(ServerConfig::default()).await.unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let core = core_in(tmp.path()).await;
    let before = prism_core::model::now_ms();
    let paths = [
        ("/status/403", true),
        ("/challenge", true),
        ("/status/404", false),
        ("/file/a.pdf?size=2000&seed=1", false),
    ];
    let items: Vec<Value> = paths
        .iter()
        .map(|(p, _)| json!({"url": server.url(p), "kind": "link"}))
        .collect();
    core.handle(
        json!({"type": "batch", "title": "Books", "kind": "links", "start": "now",
        "pageUrl": "https://example.com/", "items": items}),
    )
    .await;
    for (path, refused) in paths {
        let url = server.url(path);
        let id = known(&core, &url).await["id"].as_str().unwrap().to_string();
        until(path, || {
            matches!(
                core.item(&id).unwrap().status,
                Status::Failed | Status::Completed
            )
        })
        .await;
        let at = known(&core, &url).await["refusedAt"].as_i64();
        assert_eq!(at.is_some_and(|at| at >= before), refused, "{path}: {at:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_site_becomes_a_source_only_by_what_the_app_wrote_itself() {
    let tmp = tempfile::tempdir().unwrap();
    let core = core_in(tmp.path()).await;
    let r = core
        .handle(json!({"type": "hello", "protocol": 1, "version": "1.4.0", "browser": "chrome"}))
        .await;
    let features = r["features"].as_array().unwrap();
    assert!(features.contains(&json!("sources")), "{r}");
    let has = |url: &'static str| core.handle(json!({"type": "sourceHas", "pageUrl": url}));
    let r = has("https://archive.org/details/x").await;
    assert_eq!(
        (&r["ok"], &r["source"]["added"]),
        (&json!(true), &json!(false)),
        "{r}"
    );
    assert!(has("https://kitab.example/").await["source"].is_null());
    for bad in [
        json!({"type": "sourceLook"}),
        json!({"type": "sourceLook", "pageUrl": 5}),
        json!({"type": "sourceLook", "pageUrl": "about:blank"}),
        json!({"type": "sourceLook", "pageUrl": format!("https://a.example/{}", "x".repeat(9000))}),
        json!({"type": "sourceTeach", "pageUrl": "https://kitab.example/"}),
        json!({"type": "sourceAdd"}),
        json!({"type": "sourceAdd", "draft": "made-up"}),
        // A description from the browser is never taken.
        json!({"type": "sourceAdd", "recipe": "{\"id\":\"x\"}", "draft": ""}),
    ] {
        let r = core.handle(bad.clone()).await;
        assert_eq!(r["ok"], false, "{bad} {r}");
    }
    // The home network isn't asked, and the window can say why.
    let r = core
        .handle(json!({"type": "sourceLook", "pageUrl": "http://192.168.1.1/?s=x"}))
        .await;
    assert_eq!(r["error"]["code"], "source-home", "{r}");
    assert_eq!(core.hub_sources().iter().filter(|s| s.added).count(), 0);
}
