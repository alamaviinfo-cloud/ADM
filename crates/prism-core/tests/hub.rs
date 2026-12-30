//! Pictures, "Search inside videos" and followed channels, through the core.
//! The live ones: `cargo test -p prism-core --test hub -- --ignored --nocapture`, with
//! `ADM_TOOLS_DIR` naming a tools folder to copy (yt-dlp, ffmpeg, the speech recognizer).

use std::path::{Path, PathBuf};
use std::time::Duration;

use prism_core::follow::FollowRequest;
use prism_core::manager::pages::{NEEDS_BROWSER, PageRequest};
use prism_core::manager::pictures::{PictureEntry, PicturesDecision};
use prism_core::manager::{Core, CoreOptions, NewItem, StartMode};
use prism_core::model::{DownloadItem, Status};
use prism_video::RequestContext;
use serde_json::json;
use tempfile::TempDir;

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
        "antivirus": {"enabled": false},
    }))
    .unwrap();
    core
}

async fn finished(core: &Core, ids: &[String]) -> Vec<DownloadItem> {
    for _ in 0..1200 {
        let items: Vec<_> = ids.iter().filter_map(|i| core.item(i)).collect();
        if let Some(bad) = items.iter().find(|i| i.status == Status::Failed) {
            panic!("{}: {:?}", bad.file_name, bad.error);
        }
        if items.len() == ids.len() && items.iter().all(|i| i.status == Status::Completed) {
            return items;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!(
        "not finished: {:?}",
        ids.iter().map(|i| core.item(i)).collect::<Vec<_>>()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn picked_pictures_go_into_their_own_folder() {
    let site =
        axum::Router::new().route("/{name}", axum::routing::get(|| async { vec![7u8; 5000] }));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, site).await.unwrap() });

    let dir = TempDir::new().unwrap();
    let core = core_in(dir.path()).await;
    let entry = |n: &str| PictureEntry {
        url: format!("http://{addr}/{n}"),
        file_name: n.into(),
        video: n.ends_with(".mp4"),
    };
    let items = core
        .confirm_pictures(PicturesDecision {
            page_url: "https://example.com/p/1".into(),
            title: Some("../Spring: a/b".into()),
            entries: vec![
                entry("one.jpg"),
                entry("two.mp4"),
                PictureEntry {
                    url: "file:///etc/hosts".into(),
                    file_name: "no.jpg".into(),
                    video: false,
                },
                PictureEntry {
                    url: format!("http://{addr}/x"),
                    file_name: "../../out.jpg".into(),
                    video: false,
                },
            ],
            save_dir: Some(dir.path().join("pics")),
            own_folder: true,
            mode: StartMode::Now,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(items.len(), 3, "only web addresses");
    let ids: Vec<String> = items.into_iter().map(|i| i.id).collect();
    let done = finished(&core, &ids).await;
    let folder = done[0].save_dir.clone();
    assert_eq!(
        folder.parent().unwrap(),
        dir.path().join("pics"),
        "one folder, inside the one picked"
    );
    for i in &done {
        assert_eq!(i.save_dir, folder, "clips stay with the pictures");
        assert!(i.path().is_file());
        assert_eq!(core.last_of_post(i), Some(true), "they finish as one");
    }
    let alone = core
        .add_items(
            vec![NewItem {
                url: format!("http://{addr}/alone.jpg"),
                ..Default::default()
            }],
            StartMode::Later,
        )
        .unwrap();
    assert_eq!(core.last_of_post(&alone[0]), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_becomes_one_file() {
    use axum::response::Html;
    let words = "Mercimek yıkanır, soğan kavrulur. ".repeat(20);
    let page = format!(
        "<html><head><title>Mercimek /  Çorbası</title><link rel=stylesheet href=/s.css>\
         <script src=/x.js></script></head><body><img src=pot.png><p>{words}</p></body></html>"
    );
    let site = axum::Router::new()
        .route(
            "/soup",
            axum::routing::get(move || async move { Html(page) }),
        )
        .route(
            "/app",
            axum::routing::get(|| async {
                Html("<html><div id=root></div><script>go()</script></html>")
            }),
        )
        .route(
            "/s.css",
            axum::routing::get(|| async { ([("content-type", "text/css")], "p{color:#123456}") }),
        )
        .route(
            "/pot.png",
            axum::routing::get(|| async { ([("content-type", "image/png")], vec![1u8, 2, 3]) }),
        );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, site).await.unwrap() });
    let dir = TempDir::new().unwrap();
    let core = core_in(dir.path()).await;
    let at = |p: &str| PageRequest {
        url: format!("http://{addr}{p}"),
        ..Default::default()
    };

    let item = core.freeze_page(at("/soup")).await.unwrap();
    assert_eq!(item.status, Status::Completed);
    assert!(item.file_name.starts_with("Mercimek"), "{}", item.file_name);
    let html = std::fs::read_to_string(item.path()).unwrap();
    assert!(
        html.contains("data:image/png,%01%02%03"),
        "pictures inside: {html}"
    );
    assert!(html.contains("data:text/css"), "styles inside");
    assert!(
        html.contains("soğan") && !html.contains("/x.js"),
        "text stays, scripts go"
    );
    assert!(
        !html.contains(&format!("src=\"http://{addr}")),
        "nothing is asked for again"
    );
    // The same page again doesn't replace the first copy.
    assert_ne!(
        core.freeze_page(at("/soup")).await.unwrap().path(),
        item.path()
    );

    let e = core.freeze_page(at("/app")).await.unwrap_err();
    assert_eq!(e.to_string(), NEEDS_BROWSER);

    // From the browser: the page as it stands in the tab, with its pictures.
    let mhtml = "From: <Saved by Blink>\r\nSnapshot-Content-Location: https://example.com/me\r\nSubject: Me\r\n\
        MIME-Version: 1.0\r\nContent-Type: multipart/related;\r\n\ttype=\"text/html\";\r\n\tboundary=\"--B--\"\r\n\r\n\r\n\
        ----B--\r\nContent-Type: text/html\r\nContent-Transfer-Encoding: quoted-printable\r\nContent-Location: https://example.com/me\r\n\r\n\
        <html><head><title>Hesab=C4=B1m</title></head><body>Merhaba<img src=3D\"https://example.com/a.png\"></body></html>\r\n\
        ----B--\r\nContent-Type: image/png\r\nContent-Transfer-Encoding: base64\r\nContent-Location: https://example.com/a.png\r\n\r\nAQID\r\n\
        ----B----\r\n";
    let item = core
        .freeze_page(PageRequest {
            url: "https://example.com/me".into(),
            data: Some(mhtml.into()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(item.file_name, "Hesabım.html");
    let html = std::fs::read_to_string(item.path()).unwrap();
    assert!(
        html.contains("Merhaba") && html.contains("src=\"data:image/png"),
        "{html}"
    );

    assert!(
        core.freeze_page(PageRequest {
            url: "file:///etc/hosts".into(),
            ..Default::default()
        })
        .await
        .is_err()
    );
}

/// A core whose tools are a copy of `ADM_TOOLS_DIR`.
async fn live_core(dir: &Path) -> Core {
    let tools = std::env::var("ADM_TOOLS_DIR").expect("ADM_TOOLS_DIR");
    std::fs::create_dir_all(dir.join("data")).unwrap();
    let ok = std::process::Command::new("cp")
        .args(["-Rc", &tools])
        .arg(dir.join("data/tools"))
        .status()
        .unwrap();
    assert!(ok.success());
    core_in(dir).await
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn an_album_downloads() {
    let dir = TempDir::new().unwrap();
    let core = live_core(dir.path()).await;
    let url = "https://www.instagram.com/p/CUbHfhpswxt/";
    let g = core
        .probe_video(url, RequestContext::default())
        .await
        .unwrap();
    assert_eq!(g["kind"], "gallery");
    let entries: Vec<PictureEntry> = serde_json::from_value(g["entries"].clone()).unwrap();
    let items = core
        .confirm_pictures(PicturesDecision {
            page_url: url.into(),
            title: g["title"].as_str().map(String::from),
            entries,
            own_folder: true,
            mode: StartMode::Now,
            ..Default::default()
        })
        .unwrap();
    let ids: Vec<String> = items.into_iter().map(|i| i.id).collect();
    for i in finished(&core, &ids).await {
        let head = std::fs::read(i.path()).unwrap();
        println!("{} {}", i.path().display(), head.len());
        assert!(
            head.starts_with(&[0xff, 0xd8]) || head.starts_with(b"RIFF"),
            "a picture"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn a_followed_channel_brings_its_videos_and_their_words() {
    let dir = TempDir::new().unwrap();
    let core = live_core(dir.path()).await;
    let url =
        std::env::var("ADM_CHANNEL").unwrap_or("https://www.youtube.com/@BlenderOfficial".into());
    let f = core
        .follow(FollowRequest {
            url: url.clone(),
            choice: json!({ "id": "a-m4a", "kind": "audio", "label": "M4A", "subLabel": "", "hdr": false, "container": "mp4", "accelerable": false, "audioFormat": "m4a" }),
            latest: 1,
            ..Default::default()
        })
        .await
        .unwrap();
    println!("{} {} taken {} {:?}", f.title, f.url, f.taken, f.last_title);
    assert_eq!(f.taken, 1);
    assert!(
        core.follow(FollowRequest {
            url,
            choice: f.choice.clone(),
            ..Default::default()
        })
        .await
        .is_err(),
        "twice"
    );
    let ids: Vec<String> = core.bootstrap().items.into_iter().map(|i| i.id).collect();
    assert_eq!(ids.len(), 1);
    let item = finished(&core, &ids).await.remove(0);
    println!("{} {:?}", item.path().display(), item.size);
    assert!(item.file_name.ends_with(".m4a"), "the picked format");
    assert_eq!(core.check_follow(&f.id).await.unwrap(), 0, "nothing newer");
    assert_eq!(core.bootstrap().items.len(), 1);

    assert_eq!(core.unsearched_files(), vec![item.path()]);
    assert_eq!(
        core.make_searchable(vec![item.path(), PathBuf::from("/none.mp4")]),
        1
    );
    let t = std::time::Instant::now();
    while core.searchable_files().unwrap().is_empty() {
        let jobs = core.speech_jobs();
        assert!(!jobs.iter().any(|j| j.error.is_some()), "{jobs:?}");
        assert!(t.elapsed() < Duration::from_secs(900));
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let file = core.searchable_files().unwrap().remove(0);
    let hits = core.search_spoken("blender").unwrap();
    println!(
        "{:?} {} {}s, {} times",
        t.elapsed(),
        file.info.language,
        file.info.duration,
        hits.len()
    );
    let h = hits.first().expect("a word");
    println!("{:.1}: {}", h.start, h.text);
    let clip = core
        .save_spoken_clip(&file.info.id, h.start, h.end)
        .await
        .unwrap();
    let srt = core.save_subtitles(&file.info.id).unwrap();
    println!(
        "{} {}\n{}",
        clip.display(),
        std::fs::metadata(&clip).unwrap().len(),
        srt.display()
    );
    // Listed, then deleted: the words stay until they're removed.
    core.unfollow(&f.id).unwrap();
    assert!(core.follows().is_empty());
}

/// `ADM_MHTML`: a page saved by the extension (extension/e2e/artifacts/frozen.mhtml), and
/// `ADM_PAGES`: addresses to read without a browser. The copies land in `ADM_OUT`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "real pages"]
async fn real_pages_freeze() {
    let dir = TempDir::new().unwrap();
    let core = core_in(dir.path()).await;
    let out = PathBuf::from(std::env::var("ADM_OUT").expect("ADM_OUT"));
    if let Ok(file) = std::env::var("ADM_MHTML") {
        let url = std::fs::read_to_string(Path::new(&file).with_extension("url")).unwrap();
        let req = PageRequest {
            url,
            data: Some(std::fs::read(&file).unwrap()),
            ..Default::default()
        };
        let item = core.freeze_page(req).await.unwrap();
        println!("{} {:?}", item.file_name, item.size);
        std::fs::copy(item.path(), out.join("from-browser.html")).unwrap();
    }
    for (i, url) in std::env::var("ADM_PAGES")
        .unwrap_or_default()
        .split_whitespace()
        .enumerate()
    {
        let t = std::time::Instant::now();
        match core
            .freeze_page(PageRequest {
                url: url.into(),
                ..Default::default()
            })
            .await
        {
            Ok(item) => {
                println!(
                    "{url}: {} {:?} in {:?}",
                    item.file_name,
                    item.size,
                    t.elapsed()
                );
                std::fs::copy(item.path(), out.join(format!("page-{i}.html"))).unwrap();
            }
            Err(e) => println!("{url}: {e}"),
        }
    }
}

/// A relay as ntfy is one: keeps the texts of each mailbox and hands them out as lines.
mod relay {
    use axum::Router;
    use axum::body::{Body, Bytes};
    use axum::extract::{Path, State};
    use axum::routing::{get, post};
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    pub struct Relay(pub Arc<Mutex<Vec<(String, String)>>>);

    pub async fn start() -> (String, Relay) {
        let relay = Relay::default();
        let app = Router::new()
            .route(
                "/{topic}/json",
                get(|Path(topic): Path<String>, State(r): State<Relay>| async move {
                    Body::from_stream(futures_util::stream::unfold(0usize, move |at| {
                        let (r, topic) = (r.clone(), topic.clone());
                        async move {
                            loop {
                                let next = r.0.lock().unwrap().get(at).cloned();
                                match next {
                                    Some((t, text)) => {
                                        let line = if t == topic {
                                            serde_json::json!({"id": format!("m{at}"), "event": "message", "message": text})
                                        } else {
                                            serde_json::json!({"event": "keepalive"})
                                        };
                                        return Some((Ok::<_, std::io::Error>(format!("{line}\n")), at + 1));
                                    }
                                    None => tokio::time::sleep(std::time::Duration::from_millis(20)).await,
                                }
                            }
                        }
                    }))
                }),
            )
            .route("/file.bin", get(|| async { vec![7u8; 5000] }))
            .route(
                "/article",
                get(|| async {
                    axum::response::Html(format!("<html><title>Tarif</title><body><p>{}</p></body></html>", "mercimek ".repeat(60)))
                }),
            )
            .route(
                "/{topic}",
                post(|Path(topic): Path<String>, State(r): State<Relay>, body: Bytes| async move {
                    r.0.lock().unwrap().push((topic, String::from_utf8(body.to_vec()).unwrap()));
                }),
            )
            .with_state(relay.clone());
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        (base, relay)
    }
}

/// Links left at the relay while the computer was off become downloads, and the phone hears it.
#[tokio::test(flavor = "multi_thread")]
async fn links_from_the_phone() {
    use prism_core::phone::{ANSWER, LINK, LinkState, PhoneSetup, open, seal, topic};
    let dir = TempDir::new().unwrap();
    let core = core_in(dir.path()).await;
    let (base, relay) = relay::start().await;

    let off = core
        .set_phone(PhoneSetup {
            page: Some(base.clone()),
            ..Default::default()
        })
        .unwrap();
    assert!(!off.enabled && off.link.is_none());
    let on = core
        .set_phone(PhoneSetup {
            enabled: Some(true),
            ..Default::default()
        })
        .unwrap();
    let link = on.link.unwrap();
    let key = link
        .split("#k=")
        .nth(1)
        .unwrap()
        .split('&')
        .next()
        .unwrap()
        .to_string();

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let put = |id: &str, url: &str, at: i64| {
        let text = seal(
            &key,
            LINK,
            &serde_json::json!({"id": id, "url": url, "as": "auto", "at": at}),
        )
        .unwrap();
        relay.0.lock().unwrap().push((topic(&key, LINK), text));
    };
    relay
        .0
        .lock()
        .unwrap()
        .push((topic(&key, LINK), "somebody else".into()));
    put("a", &format!("{base}/file.bin"), now);
    put("a", &format!("{base}/file.bin"), now);
    put("b", &format!("{base}/article"), now);
    // Never a file of this computer, and nothing from last week.
    put("c", "/etc/passwd", now);
    put("d", &format!("{base}/file.bin"), now - 7 * 24 * 3600 * 1000);

    let end = std::time::Instant::now() + Duration::from_secs(20);
    let links = loop {
        let l = core.phone().links;
        if l.len() == 3 && l.iter().all(|l| l.state != LinkState::Received) {
            break l;
        }
        assert!(std::time::Instant::now() < end, "{l:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let one = |id: &str| links.iter().find(|l| l.id == id).unwrap().clone();
    assert_eq!(one("a").state, LinkState::Done, "{links:?}");
    assert_eq!(one("a").downloads.len(), 1);
    assert_eq!(one("b").state, LinkState::Done, "{links:?}");
    assert_eq!(one("b").title.as_deref(), Some("Tarif.html"));
    assert_eq!(one("c").state, LinkState::Failed);
    assert_eq!(core.bootstrap().items.len(), 2);

    tokio::time::sleep(Duration::from_millis(300)).await;
    let answers: Vec<String> = relay
        .0
        .lock()
        .unwrap()
        .iter()
        .filter(|(t, _)| *t == topic(&key, ANSWER))
        .map(|(_, x)| open(&key, ANSWER, x).unwrap())
        .map(|a| {
            format!(
                "{}:{}",
                a["id"].as_str().unwrap(),
                a["state"].as_str().unwrap()
            )
        })
        .collect();
    for want in ["a:received", "a:done", "b:done", "c:failed"] {
        assert!(answers.iter().any(|a| a == want), "{want} in {answers:?}");
    }

    // A new code shuts the old one out.
    core.set_phone(PhoneSetup {
        new_code: true,
        ..Default::default()
    })
    .unwrap();
    put("e", &format!("{base}/file.bin"), now);
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(core.bootstrap().items.len(), 2);
}

/// The page and the core through a real relay: prints the address for the phone's page (served
/// from `phone/` at `ADM_PHONE_PAGE`) and waits for one link to be done.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the page open in a browser"]
async fn a_real_phone() {
    use prism_core::phone::{LinkState, PhoneSetup};
    let dir = TempDir::new().unwrap();
    let core = core_in(dir.path()).await;
    let p = core
        .set_phone(PhoneSetup {
            enabled: Some(true),
            page: std::env::var("ADM_PHONE_PAGE").ok(),
            ..Default::default()
        })
        .unwrap();
    std::fs::write(std::env::var("ADM_PHONE_LINK").unwrap(), p.link.unwrap()).unwrap();
    for _ in 0..600 {
        let l = core.phone().links;
        if !l.is_empty() && l.iter().all(|l| l.state != LinkState::Received) {
            println!("{l:#?}");
            // Let the answer go out.
            tokio::time::sleep(Duration::from_secs(3)).await;
            return;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    panic!("nothing came: {:?}", core.phone());
}
