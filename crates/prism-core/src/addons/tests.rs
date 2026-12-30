//! Installing add-ons and running them. The box is on a thread here, and the internet is made up.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::net::tests::{Made, says};
use super::net::{Ask, Reply};
use super::package::{CARD, CODE, RECIPE, pack};
use super::*;
use crate::manager::CoreOptions;

pub async fn core_at(dir: &Path) -> Core {
    let data_dir = dir.to_path_buf();
    Core::start(CoreOptions {
        data_dir,
        ipc: false,
        clipboard: false,
    })
    .await
    .unwrap()
}

/// A core whose add-ons get these answers.
pub async fn core_with(
    answer: impl Fn(&Ask) -> Reply + Send + Sync + 'static,
) -> (tempfile::TempDir, Core, Arc<Made>) {
    let dir = tempfile::tempdir().unwrap();
    let core = core_at(dir.path()).await;
    let net = Arc::new(Made::new(answer));
    *core.0.addons.wire.lock() = Some(net.clone());
    (dir, core, net)
}

pub fn card(id: &str, version: &str, hosts: &[&str]) -> String {
    json!({"id": id, "name": "Örnek", "version": version, "api": 1, "author": "Ayşe", "home": "https://ornek.org",
        "license": "MIT", "about": {"en": "Searches."}, "hosts": hosts, "source": {"kinds": ["document"]}}).to_string()
}

pub fn coded(id: &str, code: &str) -> Vec<u8> {
    packed(&card(id, "1.0", &["ornek.org"]), (CODE, code))
}

pub fn packed(card: &str, body: (&str, &str)) -> Vec<u8> {
    let files = [(CARD, card), body].map(|(n, t)| (n.to_string(), t.as_bytes().to_vec()));
    pack(&files.into()).unwrap()
}

/// Offers a package as a file.
pub fn offer(core: &Core, bytes: &[u8]) -> Result<AddonOffer> {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), bytes).unwrap();
    core.addon_offer_file(file.path())
}

pub fn install(core: &Core, bytes: &[u8]) -> AddonInfo {
    core.addon_install(&offer(core, bytes).unwrap().draft)
        .unwrap()
}

async fn search(core: &Core, id: &str) -> Result<Value> {
    core.addon_call(id, "search", vec![json!({"words": "kedi"})], true)
        .await
}

fn files_in(dir: &Path) -> Vec<String> {
    let Ok(all) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut all: Vec<_> = all
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    all.sort();
    all
}

const ECHO: &str = "export const search = async ({words}) => { adm.log('looks for ' + words); return (await adm.get('https://ornek.org/?q=' + words)).text() }";

#[tokio::test]
async fn an_add_on_is_offered_then_installed() {
    let (dir, core, _) = core_with(|_| says("a")).await;
    let o = offer(&core, &coded("ornek", ECHO)).unwrap();
    assert!(o.replaces.is_none() && core.addons().is_empty());
    assert!(files_in(&dir.path().join("addons")).is_empty());
    let info = core.addon_install(&o.draft).unwrap();
    assert!(info.on && info.coded && !info.runs);
    assert_eq!(
        (info.name.as_str(), info.kinds.as_slice()),
        ("Örnek", &["document".to_string()][..])
    );
    assert_eq!(core.addons().len(), 1);
    assert_eq!(search(&core, "ornek").await.unwrap(), "a");
    assert!(core.addons()[0].runs);
    drop(core);
    // It is there again the next time.
    let core = core_at(dir.path()).await;
    *core.0.addons.wire.lock() = Some(Arc::new(Made::new(|_| says("b"))));
    assert_eq!(core.addons()[0].name, "Örnek");
    assert_eq!(search(&core, "ornek").await.unwrap(), "b");
}

#[tokio::test]
async fn one_is_offered_from_a_link() {
    let bytes = coded("ornek", ECHO);
    let (_dir, core, net) = core_with(move |a| match a.url.path() {
        "/x.admaddon" => Reply {
            status: 200,
            body: bytes.clone(),
            ..Default::default()
        },
        _ => Reply {
            status: 404,
            ..Default::default()
        },
    })
    .await;
    let o = core
        .addon_offer_link("https://b.org/x.admaddon")
        .await
        .unwrap();
    assert_eq!(
        o.addon.origin,
        Origin::Link {
            url: "https://b.org/x.admaddon".into()
        }
    );
    assert_eq!(
        core.addon_offer_link("https://b.org/yok.admaddon")
            .await
            .unwrap_err()
            .to_string(),
        MISSING
    );
    for url in [
        "http://b.org/x.admaddon",
        "https://192.168.1.1/x.admaddon",
        "x",
    ] {
        assert!(core.addon_offer_link(url).await.is_err());
    }
    assert_eq!(net.urls().len(), 2);
}

#[tokio::test]
async fn an_old_draft_is_refused() {
    let (_dir, core, _) = core_with(|_| says("")).await;
    assert_eq!(core.addon_install("x").unwrap_err().to_string(), NO_DRAFT);
    let o = offer(&core, &coded("ornek", ECHO)).unwrap();
    core.addon_install(&o.draft).unwrap();
    assert_eq!(
        core.addon_install(&o.draft).unwrap_err().to_string(),
        NO_DRAFT
    );
}

#[tokio::test]
async fn a_new_version_shows_only_its_new_sites() {
    let new = packed(
        &card("ornek", "1.1", &["yeni.org", "ornek.org"]),
        (CODE, ECHO),
    );
    let served = new.clone();
    let (dir, core, _) = core_with(move |_| Reply {
        status: 200,
        body: served.clone(),
        ..Default::default()
    })
    .await;
    install(&core, &coded("ornek", ECHO));
    let r = offer(&core, &new).unwrap().replaces.unwrap();
    assert_eq!(
        (r.version.as_str(), r.new_hosts),
        ("1.0", vec!["yeni.org".to_string()])
    );
    // Two files may come from anybody.
    assert!(!r.same_place);
    assert_eq!((r.name.as_str(), r.author.as_str()), ("Örnek", "Ayşe"));
    let o = core.addon_offer_link("https://b.org/x").await.unwrap();
    assert!(!o.replaces.unwrap().same_place);
    assert_eq!(core.addon_install(&o.draft).unwrap().version, "1.1");
    let o = core.addon_offer_link("https://b.org/x").await.unwrap();
    assert!(o.replaces.unwrap().same_place);
    let o = core.addon_offer_link("https://b.org/y").await.unwrap();
    assert!(!o.replaces.unwrap().same_place);
    assert_eq!(core.addons().len(), 1);
    // After a power cut the list may still name the older one.
    assert!(files_in(&dir.path().join("addons/ornek")).len() > 1);
    drop(core);
    let _core = core_at(dir.path()).await;
    assert_eq!(files_in(&dir.path().join("addons/ornek")).len(), 1);
}

#[tokio::test]
async fn another_ones_store_is_not_taken_over() {
    let code = "export const search = async () => { const old = await adm.store.get('a'); await adm.store.set('a', 1); return old }";
    let served = packed(&card("ornek", "2.0", &["ornek.org"]), (CODE, code));
    let (_dir, core, _) = core_with(move |_| Reply {
        status: 200,
        body: served.clone(),
        ..Default::default()
    })
    .await;
    let from = async |url: &str| {
        let o = core.addon_offer_link(url).await.unwrap();
        core.addon_install(&o.draft).unwrap();
    };
    install(&core, &coded("ornek", code));
    assert_eq!(search(&core, "ornek").await.unwrap(), Value::Null);
    assert_eq!(search(&core, "ornek").await.unwrap(), 1);
    install(&core, &coded("ornek", &format!("{code} //")));
    assert_eq!(search(&core, "ornek").await.unwrap(), Value::Null);
    from("https://b.org/x").await;
    assert_eq!(search(&core, "ornek").await.unwrap(), Value::Null);
    // A new version from the same link goes on where the old one was.
    from("https://b.org/x").await;
    assert_eq!(search(&core, "ornek").await.unwrap(), 1);
    from("https://b.org/y").await;
    assert_eq!(search(&core, "ornek").await.unwrap(), Value::Null);
}

#[tokio::test]
async fn a_list_that_cannot_be_read_loses_nothing() {
    for wrong in ["'[{'", "x'ff00ff'"] {
        let (dir, core, _) = core_with(|_| says("")).await;
        install(&core, &coded("ornek", ECHO));
        drop(core);
        let own = dir.path().join("addons/ornek");
        let before = files_in(&own);
        let db = || rusqlite::Connection::open(data_base(dir.path())).unwrap();
        let sql = format!("UPDATE settings SET value={wrong} WHERE key='addons'");
        assert_eq!(db().execute(&sql, []).unwrap(), 1);
        let core = core_at(dir.path()).await;
        assert!(core.addons().is_empty());
        assert_eq!(files_in(&own), before, "{wrong}");
        // Another one would write a new list over it.
        let o = offer(&core, &coded("baska", ECHO)).unwrap();
        assert!(core.addon_install(&o.draft).is_err());
        assert!(core.addons().is_empty());
        drop(core);
        let sql = format!("SELECT COUNT(*) FROM settings WHERE key='addons' AND value={wrong}");
        let same: i64 = db().query_row(&sql, [], |r| r.get(0)).unwrap();
        assert_eq!(same, 1, "{wrong}");
    }
}

fn data_base(dir: &Path) -> std::path::PathBuf {
    let all = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path());
    let is = |p: &std::path::PathBuf| p.extension().is_some_and(|e| e == "db" || e == "sqlite");
    all.into_iter().find(is).expect("the database")
}

#[tokio::test]
async fn a_half_done_install_leaves_the_old_one() {
    let (dir, core, _) = core_with(|_| says("")).await;
    install(&core, &coded("ornek", ECHO));
    drop(core);
    let own = dir.path().join("addons/ornek");
    let before = files_in(&own);
    std::fs::write(own.join("pkg-00000000.admaddon"), coded("ornek", "yeni")).unwrap();
    std::fs::write(own.join("pkg-11111111.admaddon.part"), "x").unwrap();
    std::fs::write(own.join("store.json"), "{}").unwrap();
    std::fs::create_dir_all(dir.path().join("addons/yarim")).unwrap();
    let core = core_at(dir.path()).await;
    *core.0.addons.wire.lock() = Some(Arc::new(Made::new(|_| says("old"))));
    assert_eq!(files_in(&own), [before, vec!["store.json".into()]].concat());
    assert_eq!(files_in(&dir.path().join("addons")), ["ornek"]);
    assert_eq!(search(&core, "ornek").await.unwrap(), "old");
}

#[tokio::test]
async fn a_package_that_was_changed_does_not_run() {
    let (dir, core, _) = core_with(|_| says("")).await;
    install(&core, &coded("ornek", ECHO));
    drop(core);
    let own = dir.path().join("addons/ornek");
    std::fs::write(
        own.join(&files_in(&own)[0]),
        coded("ornek", "export const search = () => 'other'"),
    )
    .unwrap();
    let core = core_at(dir.path()).await;
    assert!(
        search(&core, "ornek")
            .await
            .unwrap_err()
            .to_string()
            .starts_with(BAD)
    );
    assert!(core.addons()[0].trouble.starts_with(BAD));
}

#[tokio::test]
async fn off_means_no_code_runs() {
    let (_dir, core, net) = core_with(|_| says("a")).await;
    install(&core, &coded("ornek", ECHO));
    search(&core, "ornek").await.unwrap();
    core.addon_set("ornek", false).unwrap();
    let info = &core.addons()[0];
    assert!(!info.on && !info.runs);
    assert_eq!(search(&core, "ornek").await.unwrap_err().to_string(), OFF);
    assert_eq!(net.urls().len(), 1);
    core.addon_set("ornek", true).unwrap();
    assert!(search(&core, "ornek").await.is_ok());
    assert!(core.addon_set("yok", true).is_err());
    assert_eq!(search(&core, "yok").await.unwrap_err().to_string(), OFF);
}

#[tokio::test]
async fn removing_takes_its_store_too() {
    let (dir, core, _) = core_with(|_| says("")).await;
    install(
        &core,
        &coded(
            "ornek",
            "export const search = async () => { await adm.store.set('a', 1); return await adm.store.get('a') }",
        ),
    );
    assert_eq!(search(&core, "ornek").await.unwrap(), 1);
    assert!(dir.path().join("addons/ornek/store.json").exists());
    core.addon_remove("ornek").unwrap();
    assert!(core.addons().is_empty() && core.addon_log("ornek").is_empty());
    assert!(!dir.path().join("addons/ornek").exists());
}

#[tokio::test]
async fn the_store_keeps_a_megabyte() {
    let (_dir, core, _) = core_with(|_| says("")).await;
    let code = "export const search = async () => {
        await adm.store.set('a', 'old');
        const error = await adm.store.set('a', 'x'.repeat(1024 * 1024)).then(() => '', (e) => e.message);
        await adm.store.set('b', 2);
        await adm.store.remove('b');
        return [await adm.store.get('a'), error !== '', await adm.store.get('b')];
    }";
    install(&core, &coded("ornek", code));
    install(
        &core,
        &coded("baska", "export const search = () => adm.store.get('a')"),
    );
    assert_eq!(
        search(&core, "ornek").await.unwrap(),
        json!(["old", true, null])
    );
    assert_eq!(search(&core, "baska").await.unwrap(), Value::Null);
}

#[tokio::test]
async fn the_store_is_written_once_at_the_end() {
    let seen = Arc::new(parking_lot::Mutex::new(None));
    let (dir, file) = (
        seen.clone(),
        Arc::new(parking_lot::Mutex::new(None::<std::path::PathBuf>)),
    );
    let at = file.clone();
    let (_dir, core, _) = core_with(move |_| {
        *dir.lock() = at.lock().as_ref().map(|f| f.exists());
        says("")
    })
    .await;
    *file.lock() = Some(_dir.path().join("addons/ornek/store.json"));
    let code = "export const search = async () => {
        await adm.store.set('a', 1);
        await adm.get('https://ornek.org/');
        if (await adm.store.get('a') !== 1) return 'lost';
        throw new Error('late');
    }";
    install(&core, &coded("ornek", code));
    let e = search(&core, "ornek").await.unwrap_err().to_string();
    assert!(e.contains("late"), "{e}");
    assert_eq!(*seen.lock(), Some(false), "not on the disk while it works");
    let kept = std::fs::read_to_string(_dir.path().join("addons/ornek/store.json")).unwrap();
    assert_eq!(kept, r#"{"a":1}"#);
}

#[tokio::test]
async fn a_line_of_the_log_has_an_end() {
    let (_dir, core, _) = core_with(|_| says("")).await;
    let code = "export const search = () => adm.get('https://ornek.org/?' + 'a'.repeat(9000)).then(() => 1)";
    install(&core, &coded("ornek", code));
    search(&core, "ornek").await.unwrap();
    let log = core.addon_log("ornek");
    assert!(log.iter().all(|l| l.text.chars().count() <= 2001));
    assert!(log[0].text.contains("200"), "how it ended is still there");
}

#[tokio::test]
async fn a_folder_is_read_again_when_it_changes() {
    let (_dir, core, _) = core_with(|_| says("")).await;
    let dev = tempfile::tempdir().unwrap();
    let write = |code: &str| std::fs::write(dev.path().join(CODE), code).unwrap();
    std::fs::write(dev.path().join(CARD), card("ornek", "1.0", &["ornek.org"])).unwrap();
    write("export const search = () => 1");
    let o = core.addon_offer_folder(dev.path()).unwrap();
    core.addon_install(&o.draft).unwrap();
    assert_eq!(search(&core, "ornek").await.unwrap(), 1);
    write("export const search = () => 'two'");
    assert_eq!(search(&core, "ornek").await.unwrap(), "two");
    std::fs::write(dev.path().join(CARD), card("ornek", "2.0", &["ornek.org"])).unwrap();
    search(&core, "ornek").await.unwrap();
    assert_eq!(core.addons()[0].version, "2.0");
    std::fs::write(dev.path().join(CARD), "{").unwrap();
    assert!(
        search(&core, "ornek")
            .await
            .unwrap_err()
            .to_string()
            .starts_with(BAD)
    );
    // Another add-on in the same folder isn't this one.
    std::fs::write(dev.path().join(CARD), card("baska", "2.0", &["ornek.org"])).unwrap();
    assert!(
        search(&core, "ornek")
            .await
            .unwrap_err()
            .to_string()
            .starts_with(BAD)
    );
}

#[tokio::test]
async fn a_newer_search_ends_the_old_one() {
    let (_dir, core, _) = core_with(|_| says("")).await;
    let code = "export const search = async ({words}) => { if (words === 'slow') await adm.get('https://ornek.org/never'); return words }";
    install(&core, &coded("ornek", code));
    let slow = tokio::spawn({
        let core = core.clone();
        async move {
            core.addon_call("ornek", "search", vec![json!({"words": "slow"})], true)
                .await
        }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    let begun = Instant::now();
    let new = tokio::spawn({
        let core = core.clone();
        async move { search(&core, "ornek").await }
    });
    assert_eq!(slow.await.unwrap().unwrap_err().to_string(), STOPPED);
    assert!(
        begun.elapsed() < Duration::from_millis(100),
        "{:?}",
        begun.elapsed()
    );
    assert_eq!(new.await.unwrap().unwrap(), "kedi");
    assert_eq!(core.addons()[0].trouble, "");
}

#[tokio::test]
async fn calls_that_are_not_newer_wait_for_each_other() {
    let (_dir, core, _) = core_with(|_| says("")).await;
    install(
        &core,
        &coded(
            "ornek",
            "export const search = async ({n}) => { await adm.store.set('n', n); return await adm.store.get('n') }",
        ),
    );
    let call = |n: u32| core.addon_call("ornek", "search", vec![json!({"n": n})], false);
    let (a, b) = tokio::join!(call(1), call(2));
    assert_eq!((a.unwrap(), b.unwrap()), (json!(1), json!(2)));
}

#[tokio::test]
async fn an_add_on_that_stopped_runs_again_next_time() {
    let (_dir, core, _) = core_with(|_| says("")).await;
    let code = "export const search = async () => {
        const n = (await adm.store.get('n') ?? 0) + 1;
        await adm.store.set('n', n);
        if (n === 1) for (const a = [];;) a.push(new Array(1e5).fill(7));
        if (n === 2) null.b;
        return n;
    }";
    install(&core, &coded("ornek", code));
    assert_eq!(
        search(&core, "ornek").await.unwrap_err().to_string(),
        STOPPED
    );
    assert_eq!(core.addons()[0].trouble, STOPPED);
    let e = search(&core, "ornek").await.unwrap_err().to_string();
    assert!(
        e.starts_with(FAILED) && e.contains("null") && e.contains("main.js:5"),
        "{e}"
    );
    assert_eq!(search(&core, "ornek").await.unwrap(), 3);
    assert_eq!(core.addons()[0].trouble, "");
}

#[tokio::test]
async fn a_refusal_is_told_as_one() {
    let (_dir, core, _) = core_with(|a| Reply {
        status: a.url.path()[1..].parse().unwrap(),
        ..Default::default()
    })
    .await;
    install(
        &core,
        &coded(
            "ornek",
            "export const search = async ({words}) => { const r = await adm.get('https://ornek.org/' + words); if (words === '451') r.json(); return r.ok ? [1] : [] }",
        ),
    );
    let call = async |n: &str| {
        core.addon_call("ornek", "search", vec![json!({"words": n})], true)
            .await
            .map_err(|e| e.to_string())
    };
    assert_eq!(call("403").await, Err(CLOSED.into()));
    assert_eq!(call("451").await, Err(CLOSED.into()));
    assert_eq!(call("429").await, Err(BUSY.into()));
    // Nothing found is no refusal.
    assert_eq!(call("404").await, Ok(json!([])));
    assert_eq!(call("200").await, Ok(json!([1])));
}

#[tokio::test]
async fn what_it_does_is_in_its_log() {
    let (_dir, core, net) = core_with(|_| says("a")).await;
    install(&core, &coded("ornek", ECHO));
    install(
        &core,
        &coded(
            "disari",
            "export const search = async () => (await adm.get('https://baska.org/')).text()",
        ),
    );
    search(&core, "ornek").await.unwrap();
    let log = core.addon_log("ornek");
    let lines: Vec<_> = log
        .iter()
        .map(|l| (l.kind.as_str(), l.text.as_str()))
        .collect();
    assert_eq!(
        lines,
        [
            ("log", "looks for kedi"),
            ("request", "GET https://ornek.org/?q=kedi → 200, 1 B")
        ]
    );
    let e = search(&core, "disari").await.unwrap_err().to_string();
    assert!(e.starts_with(SITE) && e.contains("baska.org"), "{e}");
    assert!(
        core.addon_log("disari")
            .iter()
            .any(|l| l.kind == "error" && l.text.contains("baska.org"))
    );
    assert_eq!(net.urls().len(), 1);
    for _ in 0..150 {
        search(&core, "ornek").await.unwrap();
    }
    assert_eq!(core.addon_log("ornek").len(), 200);
}

#[tokio::test]
async fn coded_add_ons_need_the_lock() {
    let (_dir, core, _) = core_with(|_| says("")).await;
    core.0.addons.no_lock.store(true, Ordering::SeqCst);
    assert_eq!(
        offer(&core, &coded("ornek", ECHO)).unwrap_err().to_string(),
        SYSTEM
    );
    let recipe = r#"{"id":"ornek","name":"Örnek","home":"https://ornek.org","hosts":["ornek.org"],
      "search":[{"kinds":{"document":""},"url":"https://ornek.org/?q={query}","list":"r","item":{"title":"{t}","file":"{u}"}}]}"#;
    let info = install(
        &core,
        &packed(&card("ornek", "1.0", &["ornek.org"]), (RECIPE, recipe)),
    );
    assert!(!info.coded && info.on);
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n and the rest";

fn gives(body: &[u8]) -> Reply {
    Reply {
        status: 200,
        body: body.to_vec(),
        ..Default::default()
    }
}

#[tokio::test]
async fn a_picture_is_known_by_its_bytes() {
    let (_dir, core, net) = core_with(|a| match a.url.path() {
        "/1.svg" => gives(PNG),
        "/2.png" => gives(b"\xff\xd8\xff\xe0 jpeg"),
        "/3.png" => gives(b"<svg xmlns='http://www.w3.org/2000/svg'><script/></svg>"),
        "/4.png" => gives(b"<html>"),
        "/5" => gives(b"RIFF\x10\0\0\0WEBPVP8 "),
        "/6" => gives(b"GIF89a"),
        "/7" => gives(b"\0\0\0\x1cftypavif\0\0\0\0"),
        "/8" => gives(b"RIFF\x10\0\0\0WAVEfmt "),
        _ => Reply {
            status: 404,
            body: PNG.to_vec(),
            ..Default::default()
        },
    })
    .await;
    install(&core, &coded("ornek", ECHO));
    let sort = async |n: &str| {
        core.addon_picture("ornek", Some(&format!("https://ornek.org/{n}")))
            .await
            .ok()
            .map(|p| p.0)
    };
    for (n, s) in [
        ("1.svg", "image/png"),
        ("2.png", "image/jpeg"),
        ("5", "image/webp"),
        ("6", "image/gif"),
        ("7", "image/avif"),
    ] {
        assert_eq!(sort(n).await, Some(s));
    }
    for n in ["3.png", "4.png", "8", "yok"] {
        assert_eq!(sort(n).await, None, "{n}");
    }
    // Shown again without asking again.
    let asked = net.urls().len();
    assert_eq!(sort("1.svg").await, Some("image/png"));
    assert_eq!(net.urls().len(), asked);
}

#[tokio::test]
async fn a_picture_from_another_site_is_refused() {
    let (_dir, core, net) = core_with(|a| match a.url.path() {
        "/away" => Reply {
            status: 302,
            headers: [(
                "location".to_string(),
                "https://takip.org/1.png".to_string(),
            )]
            .into(),
            ..Default::default()
        },
        "/big" => gives(&[PNG, &vec![0; 5 * 1024 * 1024]].concat()),
        _ => gives(PNG),
    })
    .await;
    install(&core, &coded("ornek", ECHO));
    for url in [
        "https://takip.org/1.png",
        "https://ornek.org/away",
        "http://ornek.org/1.png",
        "https://ornek.org/big",
    ] {
        assert!(
            core.addon_picture("ornek", Some(url)).await.is_err(),
            "{url}"
        );
    }
    assert_eq!(
        net.urls(),
        ["https://ornek.org/away", "https://ornek.org/big"]
    );
    assert!(
        core.addon_picture("yok", Some("https://ornek.org/1.png"))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn an_icon_is_shown_before_and_after_it_is_installed() {
    let (_dir, core, _) = core_with(|_| says("")).await;
    let files = [
        (CARD, card("ornek", "1.0", &["ornek.org"]).into_bytes()),
        (CODE, ECHO.into()),
        (super::package::ICON, PNG.to_vec()),
    ];
    let o = offer(
        &core,
        &pack(&files.map(|(n, b)| (n.to_string(), b)).into()).unwrap(),
    )
    .unwrap();
    assert!(o.addon.icon);
    assert_eq!(*core.addon_picture(&o.draft, None).await.unwrap().1, PNG);
    core.addon_install(&o.draft).unwrap();
    core.addon_set("ornek", false).unwrap();
    assert_eq!(
        core.addon_picture("ornek", None).await.unwrap().0,
        "image/png"
    );
    install(&core, &coded("baska", ECHO));
    assert!(core.addon_picture("baska", None).await.is_err());
}

fn addon_links(
    events: &mut tokio::sync::broadcast::Receiver<crate::events::CoreEvent>,
) -> Vec<String> {
    let mut all = Vec::new();
    while let Ok(e) = events.try_recv() {
        match e {
            crate::events::CoreEvent::AddonLink { url } => all.push(url),
            crate::events::CoreEvent::CaptureRequested(_)
            | crate::events::CoreEvent::ItemsAdded(_) => panic!("a download"),
            _ => {}
        }
    }
    all
}

#[tokio::test]
async fn an_add_on_link_opens_the_card() {
    let (_dir, core, _) = core_with(|_| says("")).await;
    let mut events = core.subscribe();
    let url = "https://ornek.org/a/Ornek.ADMaddon?v=1";
    let item = crate::manager::NewItem {
        url: url.into(),
        ..Default::default()
    };
    core.capture(item, crate::events::CaptureSource::Manual);
    assert_eq!(addon_links(&mut events), [url]);
    let r = crate::ipc::IpcHandler::handle(
        &core,
        json!({"type": "download", "url": url, "source": "capture", "holdToCapture": false}),
    )
    .await;
    assert_eq!(r["accepted"], true);
    assert_eq!(addon_links(&mut events), [url]);
    assert!(core.bootstrap().items.is_empty() && core.addons().is_empty());
}

#[tokio::test]
async fn in_a_list_it_is_a_file() {
    let (_dir, core, _) = core_with(|_| says("")).await;
    let mut events = core.subscribe();
    let item = |n: u8| crate::manager::NewItem {
        url: format!("https://ornek.org/{n}.admaddon"),
        ..Default::default()
    };
    core.add_items(vec![item(1), item(2)], crate::manager::StartMode::Later)
        .unwrap();
    assert_eq!(core.bootstrap().items.len(), 2);
    while let Ok(e) = events.try_recv() {
        assert!(!matches!(e, crate::events::CoreEvent::AddonLink { .. }));
    }
    assert!(
        is_addon_link("https://a.org/x.admaddon#a")
            && !is_addon_link("http://a.org/x.admaddon")
            && !is_addon_link("https://a.org/x?f=.admaddon")
    );
}

fn about(name: &str) -> SourceCard {
    SourceCard {
        name: name.into(),
        author: "Ayşe".into(),
        about: "Benim arşivim.".into(),
    }
}

const OWN: &str = r#"{"id":"arsiv","name":"arsiv.org","home":"https://arsiv.org","hosts":["arsiv.org"],
  "search":[{"kinds":{"document":""},"url":"https://arsiv.org/?q={query}","list":"r","item":{"title":"{t}","file":"{u}","thumb":"{i}"}}]}"#;

#[tokio::test]
async fn an_own_source_becomes_a_package() {
    let (dir, core, _) = core_with(|_| says(r#"{"r":[{"t":"A","u":"https://d.org/a.pdf","i":"https://resim.org/1.jpg"},{"t":"B","u":"https://d.org/b.pdf","i":"https://arsiv.org/2.jpg"}]}"#)).await;
    core.hub_add_source(OWN).unwrap();
    let to = dir.path().join("a.admaddon");
    let added = core
        .addon_pack_source("arsiv", &about("Ayşe’nin arşivi"), false, &to)
        .await
        .unwrap();
    assert_eq!(added, ["resim.org"]);
    let p = package::read(&std::fs::read(&to).unwrap()).unwrap();
    assert_eq!(
        (
            p.manifest.name.as_str(),
            p.manifest.author.as_str(),
            p.manifest.about["en"].as_str()
        ),
        ("Ayşe’nin arşivi", "Ayşe", "Benim arşivim.")
    );
    assert_eq!(p.manifest.hosts, ["arsiv.org", "resim.org"]);
    let Body::Recipe(r) = p.body else { panic!() };
    assert_eq!(r.search[0].url, "https://arsiv.org/?q={query}");
    // The user's own source stays as it is.
    assert_eq!(
        core.hub_sources()
            .into_iter()
            .find(|s| s.id == "arsiv")
            .unwrap()
            .hosts,
        ["arsiv.org"]
    );
    assert!(
        core.addon_pack_source("arsiv", &about(""), false, &to)
            .await
            .is_err()
    );
    assert!(
        core.addon_pack_source("yok", &about("A"), false, &to)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_source_with_programs_is_not_packed() {
    let (dir, core, _) = core_with(|_| says("{}")).await;
    core.hub_add_source(&OWN.replace("document", "program"))
        .unwrap();
    let to = dir.path().join("a.admaddon");
    assert_eq!(
        core.addon_pack_source("arsiv", &about("A"), true, &to)
            .await
            .unwrap_err()
            .to_string(),
        PROGRAMS
    );
    assert!(!to.exists());
}

#[tokio::test]
async fn an_address_with_a_key_is_pointed_out() {
    let (dir, core, _) = core_with(|_| says("{}")).await;
    let to = dir.path().join("a.admaddon");
    for (n, key) in [
        "key=abc",
        "api_key=abc",
        "apikey=abc",
        "access_token=abc",
        "Token=abc",
    ]
    .iter()
    .enumerate()
    {
        let own = OWN
            .replace("?q=", &format!("?{key}&q="))
            .replace("\"arsiv\"", &format!("\"arsiv{n}\""));
        core.hub_add_source(&own).unwrap();
        let id = format!("arsiv{n}");
        assert_eq!(
            core.addon_pack_source(&id, &about("A"), false, &to)
                .await
                .unwrap_err()
                .to_string(),
            SECRET,
            "{key}"
        );
        assert!(!to.exists());
    }
    core.addon_pack_source("arsiv0", &about("A"), true, &to)
        .await
        .unwrap();
    // A word that only ends like one is none.
    core.hub_add_source(&OWN.replace("?q=", "?monkey=1&q="))
        .unwrap();
    core.addon_pack_source("arsiv", &about("A"), false, &to)
        .await
        .unwrap();
}

#[tokio::test]
async fn an_archive_in_one_list_needs_no_code() {
    const LIST: &str = r#"[{"baslik":"Kedi masalı","yazar":"Ayşe","yil":1968,"pdf":"https://ayse.org/kedi.pdf"},{"baslik":"Köpek","yazar":"Ali","yil":1970,"pdf":"https://ayse.org/kopek.pdf"}]"#;
    let (dir, core, _) = core_with(|_| says(LIST)).await;
    let own = r#"{"id":"ayse","name":"ayse.org","home":"https://ayse.org","hosts":["ayse.org"],
      "search":[{"kinds":{"document":""},"url":"https://ayse.org/liste.json","local":true,"list":"","item":{"title":"{baslik}","file":"{pdf}","by":"{yazar}","year":"{yil}"}}]}"#;
    core.hub_add_source(own).unwrap();
    let to = dir.path().join("ayse.admaddon");
    core.addon_pack_source("ayse", &about("Ayşe’nin arşivi"), false, &to)
        .await
        .unwrap();
    install(&core, &std::fs::read(&to).unwrap());
    let found = core
        .hub_search("addon:ayse", "document", "kedi", 1, "")
        .await
        .unwrap();
    assert_eq!(
        found
            .iter()
            .map(|f| (f.title.as_str(), f.by.as_str(), f.year.as_str()))
            .collect::<Vec<_>>(),
        [("Kedi masalı", "Ayşe", "1968")]
    );
}

#[tokio::test]
async fn a_folder_is_packed() {
    let (dir, core, _) = core_with(|_| says("")).await;
    let dev = tempfile::tempdir().unwrap();
    let to = dir.path().join("a.admaddon");
    std::fs::write(dev.path().join(CODE), ECHO).unwrap();
    assert!(
        core.addon_pack_folder(dev.path(), &to)
            .unwrap_err()
            .to_string()
            .starts_with(BAD)
    );
    assert!(!to.exists());
    std::fs::write(dev.path().join(CARD), card("ornek", "1.0", &["ornek.org"])).unwrap();
    core.addon_pack_folder(dev.path(), &to).unwrap();
    assert_eq!(core.addon_offer_file(&to).unwrap().addon.id, "ornek");
}

#[tokio::test]
async fn it_is_told_the_language_of_the_window() {
    let (_dir, core, _) = core_with(|_| says("")).await;
    install(
        &core,
        &coded("ornek", "export const search = () => adm.lang"),
    );
    assert_eq!(search(&core, "ornek").await.unwrap(), "en");
    core.addon_language("tr");
    assert_eq!(search(&core, "ornek").await.unwrap(), "tr");
}

#[tokio::test]
async fn a_package_that_was_replaced_meanwhile_is_not_remembered() {
    let (_dir, core, _) = core_with(|_| says("")).await;
    let old = Arc::new(package::read(&coded("ornek", "export const search = () => 1")).unwrap());
    install(&core, &coded("ornek", "export const search = () => 2"));
    let mut st = core.0.addons.state.lock();
    let i = st.find("ornek").unwrap();
    i.remember(&old);
    assert!(i.package.is_none());
    // A folder that was read keeps what was switched meanwhile.
    i.record.on = false;
    i.renew(&old, "state".into());
    assert!(!i.record.on && i.package.is_some() && i.record.sha256 == old.sha256);
}

#[tokio::test]
async fn one_without_code_leaves_a_log_too() {
    let (_dir, core, _) = core_with(|a| match a.url.query() {
        Some("q=kedi") => says(r#"{"r": [{"t": "Kedi", "u": "https://ornek.org/kedi.pdf"}]}"#),
        _ => Reply {
            status: 403,
            ..Default::default()
        },
    })
    .await;
    let recipe = r#"{"id":"ornek","name":"Örnek","home":"https://ornek.org","hosts":["ornek.org"],
      "search":[{"kinds":{"document":""},"url":"https://ornek.org/?q={query}","list":"r","item":{"title":"{t}","file":"{u}"}}]}"#;
    install(
        &core,
        &packed(&card("ornek", "1.0", &["ornek.org"]), (RECIPE, recipe)),
    );
    let search = async |q: &str| core.hub_search("addon:ornek", "document", q, 1, "").await;
    assert!(search("ev").await.is_err());
    assert_eq!(core.addons()[0].trouble, crate::hub::CLOSED);
    search("kedi").await.unwrap();
    assert_eq!(core.addons()[0].trouble, "");
    let log: Vec<_> = core.addon_log("ornek");
    let log: Vec<_> = log
        .iter()
        .map(|l| (l.kind.as_str(), l.text.as_str()))
        .collect();
    assert_eq!(
        log[0],
        ("request", "GET https://ornek.org/?q=ev → 403, 0 B")
    );
    assert_eq!(log[1].0, "error");
    assert!(log[2].1.starts_with("GET https://ornek.org/?q=kedi → 200"));
}

#[tokio::test]
async fn a_packed_page_in_an_old_encoding() {
    let (_dir, core, _) = core_with(|_| Reply {
        status: 200,
        headers: [(
            "content-type".to_string(),
            "text/html; charset=windows-1254".to_string(),
        )]
        .into(),
        body: b"<ul class='books'><li><h2><a href='/a.pdf'>\xdeark\xfd \xf0</a></h2></li></ul>"
            .to_vec(),
        ..Default::default()
    })
    .await;
    let recipe = r#"{"id":"ornek","name":"Örnek","home":"https://ornek.org","hosts":["ornek.org"],
      "search":[{"kinds":{"document":""},"url":"https://ornek.org/?q={query}","list":"entries",
        "html":{"list":"ul.books > li","title":"h2","link":"h2 a"},"item":{"title":"{title}","files":"{link}","page":"{link}"}}],
      "files":{"list":"files","item":{"name":"{name}","url":"{url}"}}}"#;
    install(
        &core,
        &packed(&card("ornek", "1.0", &["ornek.org"]), (RECIPE, recipe)),
    );
    let found = core.hub_search("addon:ornek", "document", "kedi", 1, "");
    assert_eq!(found.await.unwrap()[0].title, "Şarkı ğ");
}

#[tokio::test]
async fn the_log_says_which_limit_was_hit() {
    let (_dir, core, _) = core_with(|_| says("")).await;
    let hoards =
        "export const search = () => { for (const a = [];;) a.push(new Array(1e5).fill(7)) }";
    install(&core, &coded("ornek", hoards));
    assert_eq!(
        search(&core, "ornek").await.unwrap_err().to_string(),
        STOPPED
    );
    let log = core.addon_log("ornek");
    assert_eq!(
        log.last().unwrap().text,
        "addon-stopped (more than 64 MB of memory)"
    );
}

#[tokio::test]
async fn a_large_package_says_so() {
    let (_dir, core, _) = core_with(|_| gives(&vec![0; MAX_PACKAGE + 1])).await;
    let e = core.addon_offer_link("https://b.org/x.admaddon").await;
    let e = e.unwrap_err().to_string();
    assert!(e.starts_with(BAD) && e.contains("2 MB"), "{e}");
}

/// A card with pages and settings.
fn full(version: &str, change: impl FnOnce(&mut Value)) -> String {
    let mut v: Value = serde_json::from_str(&card("ornek", version, &["ornek.org"])).unwrap();
    v["screens"] = json!([{"id": "yeni", "title": {"en": "New"}}]);
    v["settings"] = json!([
        {"id": "dil", "type": "choice", "label": {"en": "Language"}, "options": ["tr", "ug"]},
        {"id": "hepsi", "type": "switch", "label": {"en": "All"}},
        {"id": "ad", "type": "text", "label": {"en": "Name"}},
        {"id": "anahtar", "type": "secret", "label": {"en": "Key"}},
    ]);
    change(&mut v);
    v.to_string()
}

fn values(v: Value) -> BTreeMap<String, Value> {
    serde_json::from_value(v).unwrap()
}

/// What the windows see of the settings.
fn shown(core: &Core) -> Value {
    let info = core.addons().remove(0);
    let all = info.settings.into_iter().map(|s| (s.part.id, s.value));
    Value::Object(all.collect())
}

const TELLS: &str = "export const search = () => adm.settings";

#[tokio::test]
async fn settings_are_given_to_the_code() {
    let (dir, core, _) = core_with(|_| says("")).await;
    install(&core, &packed(&full("1.0", |_| ()), (CODE, TELLS)));
    assert_eq!(
        search(&core, "ornek").await.unwrap(),
        json!({"dil": "tr", "hepsi": false, "ad": "", "anahtar": ""})
    );
    let chosen = json!({"dil": "ug", "hepsi": true, "anahtar": "gizli söz"});
    core.addon_configure("ornek", values(chosen)).unwrap();
    let now = json!({"dil": "ug", "hepsi": true, "ad": "", "anahtar": "gizli söz"});
    assert_eq!(search(&core, "ornek").await.unwrap(), now);
    drop(core);
    let core = core_at(dir.path()).await;
    assert_eq!(search(&core, "ornek").await.unwrap(), now);
}

#[tokio::test]
async fn only_what_fits_is_kept() {
    let (_dir, core, _) = core_with(|_| says("")).await;
    install(&core, &packed(&full("1.0", |_| ()), (CODE, TELLS)));
    let before = shown(&core);
    for wrong in [
        json!({"dil": "fr"}),
        json!({"yok": "x"}),
        json!({"hepsi": "evet"}),
        json!({"ad": "a".repeat(501)}),
        json!({"ad": "a\nb"}),
        json!({"ad": null}),
        // One wrong value and none is kept.
        json!({"ad": "iyi", "dil": 3}),
    ] {
        let e = core.addon_configure("ornek", values(wrong.clone()));
        assert!(e.is_err(), "{wrong}");
    }
    assert_eq!(shown(&core), before);
    assert!(core.addon_configure("yok", values(json!({}))).is_err());
}

#[tokio::test]
async fn settings_stay_with_their_place() {
    let new = packed(
        &full("2.0", |v| {
            v["settings"][0]["options"] = json!(["ug", "kk"]);
            v["settings"][1]["type"] = json!("text");
            // What was a secret isn't shown now.
            v["settings"][3]["type"] = json!("text");
        }),
        (CODE, TELLS),
    );
    let old = packed(&full("1.0", |_| ()), (CODE, TELLS));
    let (_dir, core, _) =
        core_with(move |a| gives(if a.url.query().is_some() { &new } else { &old })).await;
    let from = async |url: &str| {
        let o = core.addon_offer_link(url).await.unwrap();
        core.addon_install(&o.draft).unwrap();
    };
    let chosen = || values(json!({"dil": "ug", "hepsi": true, "ad": "Ayşe", "anahtar": "gizli"}));
    from("https://b.org/a.admaddon").await;
    core.addon_configure("ornek", chosen()).unwrap();
    from("https://b.org/a.admaddon").await;
    assert_eq!(
        shown(&core),
        json!({"dil": "ug", "hepsi": true, "ad": "Ayşe", "anahtar": true})
    );
    from("https://c.org/a.admaddon").await;
    assert_eq!(
        shown(&core),
        json!({"dil": "tr", "hepsi": false, "ad": "", "anahtar": false})
    );

    let mut st = core.0.addons.state.lock();
    let i = st.find("ornek").unwrap();
    i.record.settings = chosen();
    let served = package::read(&packed(
        &full("2.0", |v| {
            v["settings"][0]["options"] = json!(["kk", "tr"]);
            v["settings"][1]["type"] = json!("text");
            v["settings"][3]["type"] = json!("text");
        }),
        (CODE, TELLS),
    ));
    i.renew(&Arc::new(served.unwrap()), String::new());
    assert_eq!(i.record.settings, values(json!({"ad": "Ayşe"})));
}

#[tokio::test]
async fn a_secret_is_not_shown() {
    let (_dir, core, _) = core_with(|_| says("")).await;
    let code = "export const search = async () => {
        adm.log('with', adm.settings.anahtar);
        await adm.get('https://ornek.org/?k=' + encodeURIComponent(adm.settings.anahtar));
        await adm.get('https://ornek.org/' + adm.settings.anahtar + '?k=' + adm.settings.anahtar);
        await adm.get('https://ornek.org/?' + 'k=' + encodeURIComponent(adm.settings.anahtar).replaceAll('%20', '+'));
        throw new Error('bad ' + adm.settings.anahtar);
    };
    export const screen = () => adm.get('ornek/' + adm.settings.anahtar);";
    install(&core, &packed(&full("1.0", |_| ()), (CODE, code)));
    let secret = "gizli söz/1'";
    core.addon_configure("ornek", values(json!({"anahtar": secret})))
        .unwrap();
    // What an error says is shown in the window.
    let told = [
        search(&core, "ornek").await.unwrap_err().to_string(),
        core.addon_screen("ornek", "yeni", json!({}))
            .await
            .unwrap_err()
            .to_string(),
    ];
    assert!(told.iter().all(|t| t.starts_with(FAILED)), "{told:?}");
    assert_eq!(shown(&core)["anahtar"], json!(true));
    let all = json!([told, core.addons(), core.addon_log("ornek")]).to_string();
    for trace in [secret, "gizli", "s%C3%B6z", "s\\u00f6z"] {
        assert!(!all.contains(trace), "{trace}: {all}");
    }
    assert_eq!(core.addon_log("ornek").len(), 6);
}

fn tells_page(parts: &str) -> Vec<u8> {
    let code = format!("export const screen = (id, {{state}}) => ({{ parts: {parts} }});");
    packed(
        &full("1.0", |v| {
            v.as_object_mut().unwrap().remove("source");
        }),
        (CODE, &code),
    )
}

async fn page(core: &Core, state: Value) -> Result<Value> {
    let parts = core.addon_screen("ornek", "yeni", state).await?;
    Ok(serde_json::to_value(parts)?)
}

#[tokio::test]
async fn a_page_is_read() {
    let (_dir, core, _) = core_with(|_| says("")).await;
    install(
        &core,
        &tells_page(
            r#"[
        {type: 'heading', text: '<b>Yeni</b> &amp; eski'}, {type: 'text', text: 'bir\n\niki'},
        {type: 'search', id: 'ara', label: 'Ara', state: {sayfa: 1}},
        {type: 'choice', id: 'dil', options: ['tr', {id: 'ug', label: 'Uygurca'}, 7, 'tr', null]},
        {type: 'button', label: id + ' ' + state.sayfa, state: {sayfa: 2}},
        {type: 'link', text: 'Site', url: 'http://ornek.org/a b'},
        {type: 'grid', items: [
            {id: 1, title: 'Kitap', kind: 'document', thumb: 'https://ornek.org/1.jpg', files: [{url: 'https://ornek.org/a.pdf'}]},
            {title: 'Oda', note: 12, thumb: 'https://takip.org/1.jpg', state: {oda: 3}}]},
    ]"#,
        ),
    );
    assert_eq!(core.addons()[0].screens[0].id, "yeni");
    let p = page(&core, json!({"sayfa": 1})).await.unwrap();
    assert_eq!(p[0], json!({"type": "heading", "text": "Yeni & eski"}));
    assert_eq!(p[1], json!({"type": "text", "text": "bir\n\niki"}));
    assert_eq!(
        p[2],
        json!({"type": "search", "id": "ara", "label": "Ara", "state": {"sayfa": 1}})
    );
    assert_eq!(
        p[3]["options"],
        json!([{"id": "tr", "label": "tr"}, {"id": "ug", "label": "Uygurca"}, {"id": "7", "label": "7"}])
    );
    assert_eq!(
        p[4],
        json!({"type": "button", "label": "yeni 1", "state": {"sayfa": 2}})
    );
    assert_eq!(
        p[5],
        json!({"type": "link", "text": "Site", "url": "https://ornek.org/a%20b"})
    );
    let items = &p[6]["items"];
    assert_eq!(items[0]["is"], "work");
    assert_eq!(items[0]["work"]["source"], "addon:ornek");
    assert_eq!(items[0]["work"]["thumb"], "https://ornek.org/1.jpg");
    assert_eq!(
        items[1],
        json!({"is": "way", "title": "Oda", "note": "12", "thumb": "", "state": {"oda": 3}})
    );
}

#[tokio::test]
async fn bad_parts_are_left_out() {
    let (_dir, core, _) = core_with(|_| says("")).await;
    install(
        &core,
        &tells_page(
            r#"[
        null, 7, {type: 'html', text: '<script>'}, {type: 'heading'}, {type: 'button', label: 'x', state: [1]},
        {type: 'choice', id: 'a', options: []}, {type: 'link', text: 'x', url: 'javascript:alert(1)'},
        {type: 'list', items: [{id: 1, title: 'Tür yok'}, {id: 2, title: 'Kur', kind: 'program'}, {id: 3, title: 'İyi', kind: 'audio'},
            {id: 3, title: 'Aynı', kind: 'audio'}, null]},
        {type: 'text', text: 'son'},
    ]"#,
        ),
    );
    let p = page(&core, json!({})).await.unwrap();
    assert_eq!(p.as_array().unwrap().len(), 2);
    assert_eq!(p[0]["items"].as_array().unwrap().len(), 1);
    assert_eq!(p[1]["text"], "son");
    let log: Vec<_> = core
        .addon_log("ornek")
        .into_iter()
        .map(|l| l.text)
        .collect();
    assert!(
        log.contains(&"part 3: no such type: html".to_string()),
        "{log:?}"
    );
    assert!(
        log.contains(&"part 8, item 2: no kind that is known".to_string()),
        "{log:?}"
    );
}

#[tokio::test]
async fn a_long_text_stays_whole() {
    let (_dir, core, _) = core_with(|_| says("")).await;
    install(
        &core,
        &tells_page(
            "[{type: 'text', text: 'a'.repeat(1500)}, {type: 'text', text: 'b'.repeat(3000)}, {type: 'grid'}]",
        ),
    );
    let p = page(&core, json!({})).await.unwrap();
    let long = |i: usize| p[i]["text"].as_str().unwrap().len();
    assert_eq!((long(0), long(1)), (1500, 2000));
    let log: Vec<_> = core
        .addon_log("ornek")
        .into_iter()
        .map(|l| l.text)
        .collect();
    assert_eq!(
        log,
        [
            "part 2, only its first 2000 letters are shown",
            "part 3, no list `items`"
        ]
    );
}

#[tokio::test]
async fn a_search_and_a_page_do_not_end_each_other() {
    let (_dir, core, _) = core_with(|_| says("")).await;
    let code = "export const search = async () => { for (let i = 0; i < 20; i++) await adm.get('https://ornek.org/' + i); return [] };
        export const screen = () => ({parts: [{type: 'text', text: 'here'}]});";
    install(&core, &packed(&full("1.0", |_| ()), (CODE, code)));
    let search = tokio::spawn({
        let core = core.clone();
        async move {
            core.hub_search("addon:ornek", "document", "kedi", 1, "")
                .await
        }
    });
    tokio::time::sleep(Duration::from_millis(5)).await;
    assert_eq!(page(&core, json!({})).await.unwrap()[0]["text"], "here");
    assert!(search.await.unwrap().is_ok());
}

#[tokio::test]
async fn a_long_key_can_be_kept() {
    let (_dir, core, _) = core_with(|_| says("")).await;
    install(&core, &packed(&full("1.0", |_| ()), (CODE, TELLS)));
    let long = "k".repeat(4000);
    core.addon_configure("ornek", values(json!({"anahtar": long})))
        .unwrap();
    let e = core.addon_configure("ornek", values(json!({"ad": long})));
    assert_eq!(e.unwrap_err().to_string(), format!("{VALUE}: ad"));
}

#[tokio::test]
async fn a_page_has_an_end() {
    let (_dir, core, _) = core_with(|_| says("")).await;
    install(
        &core,
        &tells_page(
            "[{type: 'text', text: 'a'}, {type: 'list', items: Array.from({length: 900}, (_, id) => ({id, title: 'x', kind: 'audio'}))}, {type: 'text', text: 'b'}]",
        ),
    );
    let p = page(&core, json!({})).await.unwrap();
    assert_eq!(p.as_array().unwrap().len(), 2);
    assert_eq!(p[1]["items"].as_array().unwrap().len(), 498);
    for wrong in [json!({"a": "x".repeat(65 * 1024)}), json!([]), json!(null)] {
        assert!(
            page(&core, wrong)
                .await
                .unwrap_err()
                .to_string()
                .starts_with(FAILED)
        );
    }
    install(&core, &tells_page("7"));
    assert_eq!(page(&core, json!({})).await.unwrap(), json!([]));
    assert_eq!(
        core.addon_screen("ornek", "yok", json!({}))
            .await
            .unwrap_err()
            .to_string(),
        OFF
    );
    core.addon_set("ornek", false).unwrap();
    assert_eq!(page(&core, json!({})).await.unwrap_err().to_string(), OFF);
}

#[tokio::test]
async fn works_of_a_page_open_and_download() {
    let (dir, core, _) = core_with(|_| says("")).await;
    let code = "export const screen = () => ({parts: [{type: 'grid', items: [{id: 5, title: 'AC/DC', kind: 'audio'}]}]});
        export const files = ({id}) => [{url: 'https://dosya.org/' + id + '.mp3'}, {url: 'https://dosya.org/kur.pkg'}];";
    let only_pages = full("1.0", |v| {
        v.as_object_mut().unwrap().remove("source");
    });
    install(&core, &packed(&only_pages, (CODE, code)));
    let parts = core.addon_screen("ornek", "yeni", json!({})).await.unwrap();
    let Part::Grid { items } = &parts[0] else {
        panic!()
    };
    let Item::Work { work } = &items[0] else {
        panic!()
    };
    let opened = core.hub_files(work).await.unwrap();
    assert_eq!(opened.files.len(), 1);
    core.update_settings(&json!({"downloads": {"defaultDir": dir.path()}}))
        .unwrap();
    let got = core
        .hub_download(work, &opened.files, crate::manager::StartMode::Later)
        .unwrap();
    assert_eq!(got[0].url, "https://dosya.org/5.mp3");
    // It isn't a source of Discover.
    assert!(!core.hub_sources().iter().any(|s| s.addon == "ornek"));
}

#[tokio::test]
async fn a_newer_page_ends_the_older_one() {
    let (_dir, core, _) = core_with(|_| says("")).await;
    let code = "export const screen = async (id, {state}) => { if (state.n === 1) await adm.get('https://ornek.org/never'); return {parts: [{type: 'text', text: state.n}]} }";
    install(&core, &packed(&full("1.0", |_| ()), (CODE, code)));
    let old = tokio::spawn({
        let core = core.clone();
        async move { page(&core, json!({"n": 1})).await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(page(&core, json!({"n": 2})).await.unwrap()[0]["text"], "2");
    assert_eq!(old.await.unwrap().unwrap_err().to_string(), STOPPED);
}
