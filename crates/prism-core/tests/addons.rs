//! Add-ons in processes of their own, the way ADM runs them. This program is ADM here: started
//! again with the box's word it is the box, so it has its own `main` (`harness = false`).

use std::path::{Path, PathBuf};
use std::time::Duration;

use prism_core::addons::{Item, Part};
use prism_core::hub::Found;
use prism_core::manager::{Core, CoreOptions, NewItem, StartMode};
use prism_core::model::Status;
use prism_testserver::{ServerConfig, TestServer};
use serde_json::json;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some(prism_addon_box::child::FLAG) {
        prism_addon_box::child::main();
    }
    // What `cargo test` and its likes ask of every test program.
    if args.iter().any(|a| a == "--list") {
        return;
    }
    let live = args.iter().any(|a| a == "--ignored");
    if !live {
        // Nobody is asked for the community's list. SAFETY: there is no other thread yet.
        unsafe { std::env::set_var("ADM_ADDON_LIST", "none") };
    }
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        examples_can_be_read();
        println!("test examples_can_be_read ... ok");
        if live {
            the_list_is_there().await;
            println!("test the_list_is_there ... ok");
        }
        if !prism_addon_box::lock::can_lock() {
            println!("the rest is ignored: this system has no lock, so ADM takes no code");
        } else if live {
            examples_find_works().await;
            println!("test examples_find_works ... ok");
            the_page_of_an_example().await;
            println!("test the_page_of_an_example ... ok");
        } else {
            println!("test examples_find_works ... ignored, asks the internet");
            downloads_go_on_while_an_add_on_misbehaves().await;
            println!("test downloads_go_on_while_an_add_on_misbehaves ... ok");
        }
    });
}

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

fn put(core: &Core, folder: &Path) -> String {
    let offer = core.addon_offer_folder(folder).unwrap();
    core.addon_install(&offer.draft).unwrap().id
}

fn written(dir: &Path, id: &str, code: &str) -> PathBuf {
    let folder = dir.join(id);
    std::fs::create_dir_all(&folder).unwrap();
    let card = json!({
        "id": id, "name": id, "version": "1.0", "api": 1, "author": "ADM", "license": "MIT",
        "home": "https://example.org", "hosts": ["example.org"], "about": {"en": id},
        "source": {"kinds": ["document"]},
    });
    std::fs::write(folder.join("adm-addon.json"), card.to_string()).unwrap();
    std::fs::write(folder.join("main.js"), code).unwrap();
    folder
}

async fn search(core: &Core, id: &str, kind: &str, words: &str) -> Result<Vec<Found>, String> {
    let source = format!("addon:{id}");
    let found = core.hub_search(&source, kind, words, 1, "").await;
    found.map_err(|e| e.to_string())
}

/// The boxes this program has open.
#[cfg(unix)]
fn boxes() -> Vec<String> {
    let me = std::process::id().to_string();
    let out = std::process::Command::new("pgrep")
        .args(["-P", &me, "-f", "--", prism_addon_box::child::FLAG])
        .output()
        .unwrap();
    // 1 is "none"; anything else says that it wasn't asked right.
    assert!(matches!(out.status.code(), Some(0 | 1)), "{out:?}");
    let out = String::from_utf8(out.stdout).unwrap();
    out.split_whitespace().map(str::to_string).collect()
}

const SIZE: u64 = 16_000_000;

async fn downloads_go_on_while_an_add_on_misbehaves() {
    let server = TestServer::start(ServerConfig::default()).await.unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let core = core_in(tmp.path()).await;
    let sum = prism_testserver::expected_sha256(5, SIZE);
    let item = NewItem {
        url: server.url(&format!("/file/big.bin?size={SIZE}&seed=5&throttle=400K")),
        checksum: Some(format!("sha256:{sum}")),
        ..Default::default()
    };
    let id = core.add_items(vec![item], StartMode::Now).unwrap()[0]
        .id
        .clone();

    let code = |body: &str| format!("export async function search() {{ {body} }}");
    let ids = [
        ("loops", "for (;;);"),
        (
            "hoards",
            "const a = []; for (;;) a.push(new Array(1e5).fill(a.length));",
        ),
        ("waits", "await new Promise(() => {});"),
        (
            "works",
            "return [{ id: '1', title: 'A', files: [{ url: 'https://example.org/a.pdf' }] }]",
        ),
    ]
    .map(|(id, body)| put(&core, &written(tmp.path(), id, &code(body))));

    let [loops, hoards, waits, works] = &ids;
    let (looped, hoarded, waited, worked) = tokio::join!(
        search(&core, loops, "document", "x"),
        search(&core, hoards, "document", "x"),
        search(&core, waits, "document", "x"),
        search(&core, works, "document", "x"),
    );
    assert_eq!(looped.unwrap_err(), prism_core::addons::SLOW);
    assert_eq!(worked.unwrap().len(), 1);
    assert_eq!(hoarded.unwrap_err(), prism_core::addons::STOPPED);
    let waited = waited.unwrap_err();
    assert!(waited.starts_with(prism_core::addons::FAILED), "{waited}");

    // Killed from outside in the middle of its work, and the one that rests with it.
    #[cfg(unix)]
    {
        let kill = async {
            tokio::time::sleep(Duration::from_millis(800)).await;
            let open = boxes();
            assert!(open.len() >= 2, "one works, one rests: {open:?}");
            for pid in open {
                let killed = std::process::Command::new("kill")
                    .args(["-9", &pid])
                    .status();
                assert!(killed.unwrap().success());
            }
        };
        let (killed, ()) = tokio::join!(search(&core, loops, "document", "x"), kill);
        assert_eq!(killed.unwrap_err(), prism_core::addons::STOPPED);
    }
    let all = core.bootstrap().items;
    let now = all.iter().find(|i| i.id == id).unwrap();
    assert_eq!(
        now.status,
        Status::Downloading,
        "it ran through all of this"
    );
    // The one that works does so again, although its box was killed.
    assert_eq!(
        search(&core, works, "document", "y").await.unwrap().len(),
        1
    );

    let done = async {
        loop {
            let all = core.bootstrap().items;
            let now = all.iter().find(|i| i.id == id).unwrap();
            assert_ne!(now.status, Status::Failed, "{:?}", now.error);
            if now.status == Status::Completed {
                return PathBuf::from(&now.save_dir).join(&now.file_name);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    let file = tokio::time::timeout(Duration::from_secs(40), done).await;
    let bytes = std::fs::read(file.expect("the download is done in time")).unwrap();
    assert_eq!(prism_testserver::sha256_hex(&bytes), sum);

    #[cfg(unix)]
    {
        for id in &ids {
            core.addon_remove(id).unwrap();
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(boxes(), Vec::<String>::new(), "no box outlives its add-on");
    }
}

fn example(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    root.join("../../examples/addons").join(name)
}

fn examples_can_be_read() {
    for name in ["json-site", "html-site", "with-page", "own-archive"] {
        let p = prism_core::addons::package::read_folder(&example(name)).unwrap();
        assert!(p.manifest.about.contains_key("tr"), "{name}");
    }
}

/// Walks through the page of the example that has one, as somebody would.
async fn the_page_of_an_example() {
    let tmp = tempfile::tempdir().unwrap();
    let core = core_in(tmp.path()).await;
    let id = put(&core, &example("with-page"));
    let page = async |state: serde_json::Value| {
        let mut parts = core.addon_screen(&id, "rooms", state.clone()).await;
        // The museum sometimes doesn't answer at all.
        if parts.is_err() {
            parts = core.addon_screen(&id, "rooms", state).await;
        }
        parts.unwrap_or_else(|e| panic!("{e} {:?}", core.addon_log(&id)))
    };
    let first = page(json!({})).await;
    let Part::List { items } = &first[1] else {
        panic!("{first:?}")
    };
    let works = |parts: &[Part]| -> Vec<Found> {
        let grid = parts.iter().find_map(|p| match p {
            Part::Grid { items } => Some(items),
            _ => None,
        });
        let one = |i: &Item| match i {
            Item::Work { work } => Some((**work).clone()),
            Item::Way { .. } => None,
        };
        grid.into_iter().flatten().filter_map(one).collect()
    };
    // Every room has something in it.
    let rooms = items.iter().map(async |i| {
        let Item::Way { title, state, .. } = i else {
            panic!("{i:?}")
        };
        (title.clone(), state.clone())
    });
    for room in rooms {
        let (title, state) = room.await;
        let n = works(&page(state).await).len();
        assert!(n > 0, "{title} is empty");
        println!("  {title}: {n}");
    }
    let all = works(&page(json!({"words": "cat"})).await).len();
    core.addon_configure(&id, [("shown".to_string(), json!(true))].into())
        .unwrap();
    let shown = works(&page(json!({"words": "cat"})).await);
    println!("  cat: {all}, on show {}", shown.len());
    assert!(!shown.is_empty() && shown.len() < all);
    assert!(!core.hub_files(&shown[0]).await.unwrap().files.is_empty());
}

/// The community's list, from the address ADM has for it.
async fn the_list_is_there() {
    let tmp = tempfile::tempdir().unwrap();
    let list = core_in(tmp.path()).await.addon_list(true).await.unwrap();
    assert!(list.there && list.wrong.is_empty(), "{}", list.wrong);
    println!("  {} add-ons on the list", list.addons.len());
    // The next start has it without asking.
    let kept = core_in(tmp.path()).await.addon_list_kept();
    assert_eq!(kept.addons.len(), list.addons.len());
    assert!(tmp.path().join("data/addons-list.json").exists());
}

/// `cargo test -p prism-core --test addons -- --ignored`
async fn examples_find_works() {
    let tmp = tempfile::tempdir().unwrap();
    let core = core_in(tmp.path()).await;
    for (name, kind, words) in [
        ("json-site", "picture", "cat"),
        ("html-site", "document", "coffee"),
    ] {
        let id = put(&core, &example(name));
        let found = search(&core, &id, kind, words).await;
        let found = found.unwrap_or_else(|e| panic!("{name}: {e} {:?}", core.addon_log(&id)));
        assert!(!found.is_empty(), "{name}: {:?}", core.addon_log(&id));
        let opened = core.hub_files(&found[0]).await.unwrap();
        println!("{name}: {} works, {}", found.len(), found[0].title);
        println!("  {} {:?}", opened.files[0].url, opened.files[0].size);
        let near = |f: &Found| f.title.to_lowercase().contains(words);
        assert!(found.iter().any(near), "{name}: none is about {words}");
    }
}
