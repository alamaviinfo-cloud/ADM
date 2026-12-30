use serde_json::json;

use super::*;
use crate::manager::CoreOptions;

fn results(source: &str, kind: &str, answer: Value) -> Vec<Found> {
    let r = built_in().iter().find(|r| r.id == source).unwrap();
    let s = r
        .search
        .iter()
        .find(|s| s.kinds.contains_key(kind))
        .unwrap();
    read_results(r, s, kind, &answer).unwrap()
}

async fn core() -> (tempfile::TempDir, Core) {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::start(CoreOptions {
        data_dir: dir.path().into(),
        ipc: false,
        clipboard: false,
    })
    .await
    .unwrap();
    (dir, core)
}

const DEMO: &str = r#"{"id":"demo","name":"Demo","home":"https://demo.org","hosts":["demo.org"],
  "search":[{"kinds":{"video":"films"},"url":"https://demo.org/?q={query}","list":"r","item":{"title":"{t}","file":"{u}"}}]}"#;

#[test]
fn the_apps_own_sources_are_valid() {
    let ids: std::collections::HashSet<_> = built_in().iter().map(|r| &r.id).collect();
    assert_eq!(ids.len(), built_in().len());
    for r in built_in() {
        r.check().unwrap_or_else(|e| panic!("{}: {e}", r.id));
        for s in &r.search {
            for kind in s.kinds.keys() {
                let url = search_url(s, kind, "ay ışığı", 2).unwrap();
                assert!(r.may_ask(&url), "{url}");
                assert!(!url.as_str().contains('{'), "{url}");
            }
        }
    }
    // What is new can be told of the ones that sort by time.
    let sorted = |r: &&Recipe| r.search.iter().any(|s| !s.newest.is_empty());
    let sorted: Vec<_> = built_in().iter().filter(sorted).collect();
    assert_eq!(sorted.len(), 6);
    for r in sorted {
        for s in &r.search {
            Recipe::parse(&serde_json::to_string(r).unwrap()).unwrap();
            let s = recipe::newest(s, "ay ışığı", 1_700_000_000).unwrap();
            for kind in s.kinds.keys() {
                let url = search_url(&s, kind, "ay ışığı", 2).unwrap();
                assert!(
                    r.may_ask(&url) && !url.as_str().contains(['{', '}']),
                    "{url}"
                );
            }
        }
    }
    // Everything can be searched for from the start.
    for k in recipe::KINDS {
        assert!(built_in().iter().any(|r| r.kinds().contains(&k)), "{k}");
    }
}

#[test]
fn a_film_from_the_internet_archive() {
    let f = results(
        "archive",
        "video",
        json!({"response": {"docs": [
            {"identifier": "Night_1080p", "title": "Night &amp; Day", "creator": ["A", "B"], "year": 1968,
             "licenseurl": "http://creativecommons.org/licenses/publicdomain/"},
            {"identifier": "no-title"}
        ]}}),
    );
    assert_eq!(f.len(), 1);
    assert_eq!(
        (f[0].title.as_str(), f[0].by.as_str(), f[0].year.as_str()),
        ("Night & Day", "A, B", "1968")
    );
    assert_eq!(f[0].license.as_ref().unwrap().name, "Public domain");
    assert_eq!(f[0].files, "https://archive.org/metadata/Night_1080p");

    let r = built_in().iter().find(|r| r.id == "archive").unwrap();
    let files = read_files(
        r,
        "video",
        &json!({"metadata": {"identifier": "Night_1080p"}, "files": [
            {"name": "x_meta.xml", "size": "9"},
            {"name": "x.thumbs/1.jpg", "size": "9"},
            {"name": "sub dir/x.mp4", "size": "4000", "source": "original", "length": "1:35:10", "height": "1080"},
            {"name": "x_512kb.mp4", "size": "700", "source": "derivative", "length": "95.4"}
        ]}),
    );
    assert_eq!(files.len(), 2);
    assert_eq!(
        files[0].url,
        "https://archive.org/download/Night_1080p/sub%20dir/x.mp4"
    );
    assert!(files[0].best && files[0].original && !files[1].best);
    assert_eq!((files[0].seconds, files[1].seconds), (Some(5710), Some(95)));
}

#[test]
fn a_clip_from_commons_in_the_sites_order() {
    let page = |n: i64, title: &str| {
        json!({"index": n, "title": title, "imageinfo": [{"size": 46765162, "width": 1920, "height": 1080, "duration": 15.72,
            "url": "https://upload.wikimedia.org/a/Istanbul_02.ogv?utm_source=x", "descriptionurl": "https://commons.wikimedia.org/wiki/File:A",
            "extmetadata": {"Artist": {"value": "<a href=\"//x\">Some<b>one</b></a>"}, "LicenseShortName": {"value": "CC BY-SA 4.0"}}}]})
    };
    let f = results(
        "commons",
        "video",
        json!({"query": {"pages": [page(2, "File:B.ogv"), page(1, "File:A.ogv")]}}),
    );
    assert_eq!(f[0].title, "A");
    assert_eq!(f[0].file_name, "A.ogv");
    assert_eq!(f[0].by, "Some one");
    assert_eq!(
        (f[0].seconds, f[0].height, f[0].size),
        (Some(16), Some(1080), Some(46765162))
    );
    assert_eq!(f[0].license.as_ref().unwrap().name, "CC BY-SA 4.0");
}

#[test]
fn a_sites_error_is_not_an_empty_answer() {
    let r = built_in().iter().find(|r| r.id == "commons").unwrap();
    let e = read_results(
        r,
        &r.search[0],
        "video",
        &json!({"error": {"code": "too-busy"}}),
    )
    .unwrap_err();
    assert_eq!(e.to_string(), BUSY);
    assert!(results("commons", "video", json!({"batchcomplete": true})).is_empty());
}

#[test]
fn a_source_with_one_licence_for_all() {
    let f = results(
        "nasa",
        "picture",
        json!({"collection": {"items": [{"data": [{"title": "Moon", "nasa_id": "a b", "center": "HQ", "date_created": "2019-03-11T00:00:00Z"}],
            "links": [{"rel": "alternate", "href": "https://images-assets.nasa.gov/big.jpg"}, {"rel": "preview", "href": "https://images-assets.nasa.gov/a b~thumb.jpg"}]}]}}),
    );
    assert_eq!(f[0].thumb, "https://images-assets.nasa.gov/a%20b~thumb.jpg");
    assert_eq!(f[0].files, "https://images-api.nasa.gov/asset/a%20b");
    let l = f[0].license.as_ref().unwrap();
    assert_eq!((l.name.as_str(), l.commercial), ("NASA", None));
    assert!(l.url.starts_with("https://www.nasa.gov/"));
}

#[test]
fn small_readings() {
    assert_eq!(year("published 2019-03-11"), "2019");
    assert_eq!(year("12345678"), "");
    assert_eq!(address("http://a.org/x y"), "https://a.org/x%20y");
    assert_eq!(address("javascript:alert(1)"), "");
    assert_eq!(address("https://127.0.0.1/x"), "");
    assert_eq!(tidy("a < b"), "a < b");
    assert_eq!(
        tidy("Ali&#8217;nin &#x130;&#351;i &#038; &#10;x &#; &#99999999; &#xZ;"),
        "Ali’nin İşi & x &#; &#99999999; &#xZ;"
    );
    assert_eq!(seconds("0"), None);
}

/// A feed as a source of its own: what `find::feed_recipe` writes.
fn podcast(kinds: Value) -> Recipe {
    let r = json!({"id": "pod", "name": "Pod", "home": "https://a.org", "hosts": ["a.org"],
        "search": [{"kinds": kinds, "url": "https://a.org/rss", "local": true, "list": "entries",
            "item": {"title": "{title}", "by": "{by}", "seconds": "{seconds}", "inside": "files", "files": "{more}"}}],
        "files": {"list": "files", "item": {"name": "{name}", "url": "{url}", "size": "{size}"}}});
    Recipe::parse(&r.to_string()).unwrap()
}

fn items(n: usize) -> Value {
    let one = |i: usize| {
        format!(
            "<item><title>Gece Işığı {i}</title><enclosure url=\"/{i}.mp3\" length=\"5\" type=\"audio/mpeg\"/></item>"
        )
    };
    let all: String = (1..=n).map(one).collect();
    let xml = format!("<rss><channel><title>Pod</title>{all}</channel></rss>");
    read_answer(xml.as_bytes(), &Url::parse("https://a.org/rss").unwrap()).unwrap()
}

#[test]
fn a_feed_is_searched_here_page_by_page() {
    let r = podcast(json!({"audio": ""}));
    let all = read_results(&r, &r.search[0], "audio", &items(60)).unwrap();
    assert_eq!(all.len(), 60);
    let count = |words: &str, page| matching(&r, all.clone(), words, page).len();
    assert_eq!(
        (count("GECE isigi", 1), count("gece", 3), count("gece", 4)),
        (24, 12, 0)
    );
    assert_eq!(count("ışığı 60", 1), 1);
    assert_eq!((count("gündüz", 1), count("pod 60", 1)), (0, 1));
    let f = &all[0];
    assert_eq!((f.file.as_str(), f.own.len()), ("https://a.org/1.mp3", 1));
    assert!(f.own[0].best && f.files.is_empty());
    // The words never leave for a site that can't be searched.
    assert_eq!(
        search_url(&r.search[0], "audio", "gece", 1)
            .unwrap()
            .as_str(),
        "https://a.org/rss"
    );
}

#[test]
fn a_source_of_several_kinds_shows_each_under_its_own() {
    let r = podcast(json!({"audio": "", "document": ""}));
    let count = |kind| {
        read_results(&r, &r.search[0], kind, &items(3))
            .unwrap()
            .len()
    };
    assert_eq!((count("audio"), count("document")), (3, 0));
}

#[test]
fn a_web_page_is_no_answer() {
    let url = Url::parse("https://a.org/").unwrap();
    let e = read_answer(b"<!DOCTYPE html><html></html>", &url).unwrap_err();
    assert_eq!(e.to_string(), SILENT);
}

#[tokio::test]
async fn sources_are_added_switched_and_removed() {
    let (_dir, core) = core().await;
    let ids = |core: &Core| {
        core.hub_sources()
            .into_iter()
            .map(|s| (s.id, s.on, s.added))
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&core).len(), own_ids().len());
    let offered = core.offer_text(DEMO).unwrap();
    assert_eq!(offered.source.hosts, ["demo.org"]);
    // Reading it adds nothing.
    assert_eq!(ids(&core).len(), own_ids().len());
    core.hub_add_source(&offered.recipe).unwrap();
    core.hub_add_source(&offered.recipe).unwrap();
    assert_eq!(ids(&core).last().unwrap(), &("demo".into(), true, true));
    assert_eq!(ids(&core).len(), own_ids().len() + 1);
    core.hub_set_source("demo", false).unwrap();
    assert_eq!(ids(&core).last().unwrap(), &("demo".into(), false, true));
    // Changing a source doesn't switch it on.
    core.hub_add_source(&DEMO.replace("\"Demo\"", "\"New name\""))
        .unwrap();
    assert_eq!(ids(&core).last().unwrap(), &("demo".into(), false, true));
    assert!(core.hub_recipe("demo").unwrap().contains("New name"));
    assert!(core.hub_recipe("nasa").is_err());
    // What is written to a file can be read again, and says its sites first.
    let read = core
        .hub_read_sources(&core.hub_export_sources().unwrap())
        .unwrap();
    assert_eq!(
        (read.len(), read[0].source.hosts[0].as_str()),
        (1, "demo.org")
    );
    assert!(core.hub_read_sources("[]").is_err() && core.hub_read_sources("x").is_err());
    // A source that is off isn't asked.
    assert!(
        core.hub_search("demo", "video", "x", 1, "")
            .await
            .unwrap()
            .is_empty()
    );
    core.hub_remove_source("demo").unwrap();
    assert_eq!(ids(&core).len(), own_ids().len());
    assert!(core.settings().hub.off.is_empty());

    // An id of the app's own can't be taken; a source that comes with one gets another.
    let nasa = DEMO.replace("\"demo\"", "\"nasa\"");
    assert_eq!(core.hub_add_source(&nasa).unwrap_err().to_string(), TAKEN);
    assert_eq!(core.offer_text(&nasa).unwrap().source.id, "nasa-2");
    for (input, why) in [
        ("", NOT_A_SOURCE),
        ("two words", NOT_A_SOURCE),
        ("ftp://a.org/x", NOT_A_SOURCE),
        ("{\"id\": 1}", NOT_A_SOURCE),
        ("hello", HOME),
        ("http://192.168.1.5:8083/opds", HOME),
        ("https://nas.local/opds", HOME),
        ("https://user:pw@a.org/opds", HOME),
    ] {
        let e = core.hub_check_source(input).await.unwrap_err().to_string();
        assert!(e.starts_with(why), "{input}: {e}");
    }
}

#[tokio::test]
async fn what_an_address_answered() {
    let (_dir, core) = core().await;
    let from = Url::parse("https://a.org/feed?q=moon").unwrap();
    let feed = br#"<rss><channel><title>Results for moon</title><item><title>One</title><enclosure url="/1.mp3" type="audio/mpeg"/></item></channel></rss>"#;
    let Checked::Ready(o) = core.check_markup(from.as_str(), &from, feed).await.unwrap() else {
        panic!("a feed is ready")
    };
    assert!(o.recipe.contains("feed?q={query}"));
    // A search's title is about its word, so the site's name is taken.
    assert_eq!(o.source.name, "a.org");
    let whole = Url::parse("https://a.org/feed").unwrap();
    let Checked::Ready(o) = core
        .check_markup(whole.as_str(), &whole, feed)
        .await
        .unwrap()
    else {
        panic!("a feed is ready")
    };
    assert!(o.recipe.contains("\"local\":true"));
    // The same address again is the source as its owner has it, not a fresh one.
    let mine = o.recipe.replace("Results for moon", "My name");
    core.hub_add_source(&mine).unwrap();
    core.hub_set_source("a-org", false).unwrap();
    let Checked::Known(o) = core
        .check_markup(whole.as_str(), &whole, feed)
        .await
        .unwrap()
    else {
        panic!("it is known")
    };
    assert_eq!((o.source.name.as_str(), o.source.on), ("My name", false));
    // Another address of the site is another source.
    let other = Url::parse("https://a.org/other").unwrap();
    let Checked::Ready(o) = core
        .check_markup(other.as_str(), &other, feed)
        .await
        .unwrap()
    else {
        panic!("a feed is ready")
    };
    assert_eq!(o.source.id, "a-org-2");
    let news = b"<rss><channel><title>News</title><item><title>A</title><link>https://a.org/1</link></item></channel></rss>";
    let e = core.check_markup(other.as_str(), &other, news).await;
    assert_eq!(e.unwrap_err().to_string(), NO_FILES);
    let shelf = br#"<feed xmlns="http://www.w3.org/2005/Atom"><entry><title>New</title><link rel="subsection" type="application/atom+xml" href="/new"/></entry></feed>"#;
    let Checked::Choose { choices } = core
        .check_markup(whole.as_str(), &whole, shelf)
        .await
        .unwrap()
    else {
        panic!("shelves are to choose from")
    };
    assert_eq!(choices[0].url, "https://a.org/new");
    let page = core
        .check_markup(whole.as_str(), &whole, b"<html><body>Hi</body></html>")
        .await;
    assert_eq!(page.unwrap_err().to_string(), PAGE_ONLY);
}

#[tokio::test]
async fn sources_of_a_file_take_nothing_away() {
    let (_dir, core) = core().await;
    core.hub_add_source(DEMO).unwrap();
    let other = DEMO.replace("demo.org", "other.net");
    let file = format!("[{DEMO}, {other}, {}]", other.replace("Demo", "Third"));
    let offers = core.hub_read_sources(&file).unwrap();
    let ids: Vec<_> = offers.iter().map(|o| o.source.id.as_str()).collect();
    assert_eq!(ids, ["demo", "demo-2", "demo-3"]);
    for o in &offers {
        core.hub_add_source(&o.recipe).unwrap();
    }
    let hosts: Vec<_> = core
        .added_sources()
        .into_iter()
        .map(|r| r.hosts[0].clone())
        .collect();
    assert_eq!(hosts, ["demo.org", "other.net", "other.net"]);
    // A source from before the app had one with this id stays, under another.
    let old = DEMO.replace("\"demo\"", "\"arxiv\"");
    core.keep_sources(&[serde_json::from_str(&old).unwrap()])
        .unwrap();
    assert_eq!(core.added_sources()[0].id, "arxiv-2");
}

#[test]
fn a_page_of_the_sites_own_size_is_shown_whole() {
    let mut r = podcast(json!({"audio": ""}));
    r.search[0].local = false;
    let mut count = |url: &str| {
        r.search[0].url = url.into();
        read_results(&r, &r.search[0], "audio", &items(60))
            .unwrap()
            .len()
    };
    assert_eq!(count("https://a.org/?q={query}&page={page}"), 60);
    assert_eq!(count("https://a.org/?q={query}&n={count}&page={page}"), 24);
}

/// The way in for a new source: `cargo test -p prism-core --lib hub::tests::by_address -- --ignored --nocapture`
#[tokio::test]
#[ignore = "asks the internet"]
async fn by_address() {
    let (_dir, core) = core().await;
    for (address, words) in [
        ("librivox.org/rss/47", "monte cristo"),
        (
            "https://export.arxiv.org/api/query?search_query=all:moon&start=0&max_results=5",
            "coffee",
        ),
        (
            "https://www.gutenberg.org/ebooks/search.opds/?query=moon",
            "frankenstein",
        ),
    ] {
        let Checked::Ready(o) = core.hub_check_source(address).await.unwrap() else {
            panic!("{address}: not ready")
        };
        let t = core.hub_try_source(&o.recipe, words).await.unwrap();
        println!(
            "{address}: {} {:?} {} of {}, files {}, {:?}",
            o.source.name,
            o.source.kinds,
            t.found.len(),
            t.seen,
            t.files,
            t.found.first().map(|f| (&f.title, &f.by, &f.file))
        );
        assert!(!t.found.is_empty() && t.files > 0, "{address}");
    }
    let Checked::Map(m) = core
        .hub_check_source("https://doaj.org/api/search/articles/{query}?pageSize=10&page=1")
        .await
        .unwrap()
    else {
        panic!("DOAJ is to be mapped")
    };
    println!(
        "{} {} {:?}",
        m.name,
        m.url,
        m.lists[0]
            .fields
            .iter()
            .map(|f| &f.path)
            .collect::<Vec<_>>()
    );
    for (address, why) in [
        ("https://example.org/", PAGE_ONLY),
        ("https://example.org/nothing-here", MISSING),
        ("https://directory.doabooks.org/rest/search?query=x", CLOSED),
    ] {
        assert_eq!(
            core.hub_check_source(address)
                .await
                .unwrap_err()
                .to_string(),
            why,
            "{address}"
        );
    }
}

#[tokio::test]
async fn downloads_keep_the_credit_and_stay_together() {
    let (_dir, core) = core().await;
    let found = Found {
        source: "nasa".into(),
        kind: "audio".into(),
        title: "Apollo: tapes".into(),
        by: "HQ".into(),
        page: "https://nasa.gov/a".into(),
        license: License::read("", "cc-by-4.0"),
        ..Default::default()
    };
    let file = |n: &str, u: &str| FoundFile {
        name: n.into(),
        url: u.into(),
        ..Default::default()
    };
    let one = core
        .hub_download(
            &found,
            &[file("d/1.mp3", "https://nasa.gov/1.mp3")],
            StartMode::Later,
        )
        .unwrap();
    assert_eq!(one[0].file_name, "1.mp3");
    let film = Found {
        kind: "video".into(),
        title: "Cops".into(),
        ..found.clone()
    };
    let film = core
        .hub_download(
            &film,
            &[file("cops_512kb.mp4", "https://nasa.gov/cops_512kb.mp4")],
            StartMode::Later,
        )
        .unwrap();
    assert_eq!(film[0].file_name, "Cops.mp4");
    assert_eq!(
        one[0].description,
        "Apollo: tapes — HQ, CC BY 4.0 · https://nasa.gov/a"
    );
    let many = core
        .hub_download(
            &found,
            &[
                file("1.mp3", "https://nasa.gov/1.mp3"),
                file("../2.mp3", "https://nasa.gov/2.mp3"),
                file("x", "file:///etc/passwd"),
            ],
            StartMode::Later,
        )
        .unwrap();
    assert_eq!(many.len(), 2);
    assert_eq!(many[0].save_dir, many[1].save_dir);
    assert!(
        many[0]
            .save_dir
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("Apollo")
    );
    assert_eq!(many[1].file_name, "2.mp3");
    let live = Found {
        title: "AC/DC".into(),
        ..found.clone()
    };
    let two = [
        file("1.mp3", "https://nasa.gov/3.mp3"),
        file("2.mp3", "https://nasa.gov/4.mp3"),
    ];
    let live = core.hub_download(&live, &two, StartMode::Later).unwrap();
    assert!(
        live[0].save_dir.ends_with("AC-DC"),
        "{:?}",
        live[0].save_dir
    );
}

fn github(name: &str) -> Value {
    json!({"name": name, "full_name": format!("o/{name}"), "owner": {"login": "o", "avatar_url": "https://avatars.githubusercontent.com/u/1"},
           "description": "Does <b>it</b>", "pushed_at": "2026-12-01T00:00:00Z", "license": {"spdx_id": "GPL-3.0"},
           "html_url": format!("https://github.com/o/{name}")})
}

#[test]
fn a_program_from_github() {
    let f = results(
        "github",
        "program",
        json!({"items": [github("tool"), {"name": "x", "license": null}]}),
    );
    assert_eq!(f.len(), 1);
    assert_eq!(
        f[0].files,
        "https://api.github.com/repos/o/tool/releases/latest"
    );
    assert_eq!((f[0].note.as_str(), f[0].by.as_str()), ("Does it", "o"));
    assert_eq!(f[0].license.as_ref().unwrap().commercial, Some(true));
    let r = built_in().iter().find(|r| r.id == "github").unwrap();
    let sum = "ab".repeat(32);
    let files = read_files(
        r,
        "program",
        &json!({"assets": [
            {"name": "tool-linux-x64.zip", "browser_download_url": "https://github.com/o/tool/releases/download/1/tool-linux-x64.zip", "size": 5, "digest": format!("sha256:{sum}")},
            {"name": "tool-universal.dmg", "browser_download_url": "https://github.com/o/tool/releases/download/1/tool-universal.dmg", "digest": null}
        ]}),
    );
    assert!(files.iter().all(|f| !f.best));
    assert_eq!(files[0].checksum, format!("sha256:{sum}"));
    let files = system::arrange(files, "mac", "tool");
    assert_eq!(
        (files[0].name.as_str(), files[0].best),
        ("tool-universal.dmg", true)
    );
}

#[tokio::test]
async fn a_program_keeps_its_name_and_is_checked() {
    let (_dir, core) = core().await;
    let sum = format!("sha256:{}", "ab".repeat(32));
    let found = Found {
        source: "homebrew".into(),
        kind: "program".into(),
        title: "VLC media player".into(),
        version: "3.0.24".into(),
        by: "VideoLAN".into(),
        ..Default::default()
    };
    let file = |name: &str, checksum: &str| FoundFile {
        name: name.into(),
        url: "https://get.videolan.org/vlc/vlc-3.0.24-arm64.dmg".into(),
        checksum: checksum.into(),
        ..Default::default()
    };
    let one = core
        .hub_download(
            &found,
            &[file("vlc-3.0.24-arm64.dmg", &sum)],
            StartMode::Later,
        )
        .unwrap();
    assert_eq!(one[0].file_name, "vlc-3.0.24-arm64.dmg");
    // VideoLAN has a page for browsers and the file for programs.
    let sent = |i: &DownloadItem| {
        i.request.as_ref().unwrap()["user_agent"]
            .as_str()
            .map(String::from)
    };
    assert!(sent(&one[0]).unwrap().starts_with("ADM/"));
    let picky = FoundFile {
        browser: true,
        ..file("adobe.dmg", "")
    };
    let picky = core
        .hub_download(&found, &[picky], StartMode::Later)
        .unwrap();
    assert_eq!(sent(&picky[0]), None);
    assert_eq!(
        (one[0].category.as_str(), one[0].checksum.as_deref()),
        ("programs", Some(sum.as_str()))
    );
    assert!(
        one[0]
            .description
            .starts_with("VLC media player 3.0.24 — VideoLAN"),
        "{}",
        one[0].description
    );
}

#[tokio::test]
async fn catalogs_of_programs_are_sources_too() {
    let (_dir, core) = core().await;
    let of = |id: &str| core.hub_sources().into_iter().find(|s| s.id == id).unwrap();
    assert_eq!(
        (of("homebrew").systems, of("homebrew").kinds),
        (vec!["mac"], vec!["program"])
    );
    assert_eq!(of("github").systems, system::SYSTEMS);
    assert!(of("nasa").systems.is_empty());
    for s in system::SYSTEMS {
        assert!(apps::SHOPS.iter().any(|x| x.system == s), "{s}");
    }
    core.hub_set_source("homebrew", false).unwrap();
    assert!(!of("homebrew").on);
    assert!(
        core.hub_search("homebrew", "program", "vlc", 1, "mac")
            .await
            .unwrap()
            .is_empty()
    );
    // Nobody can take the name of one.
    let same = DEMO.replace("\"id\":\"demo\"", "\"id\":\"winget\"");
    assert_eq!(core.hub_add_source(&same).unwrap_err().to_string(), TAKEN);
}

#[test]
fn what_comes_packed_never_grows_beyond_its_limit() {
    use std::io::Write;
    let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    z.write_all(&vec![b'a'; 100_000]).unwrap();
    let packed = z.finish().unwrap();
    assert_eq!(unpack(&packed, 100_000).unwrap().len(), 100_000);
    assert!(unpack(&packed, 99_999).is_err() && unpack(b"no gzip", 10).is_err());
}

/// What the real sites say is new: `cargo test -p prism-core --lib newest_live -- --ignored --nocapture`
#[tokio::test]
#[ignore = "asks the internet"]
async fn newest_live() {
    let (_dir, core) = core().await;
    let since = crate::model::now_ms() / 1000 - 30 * 86400;
    let mut asked = Vec::new();
    for r in built_in() {
        for s in r.search.iter().filter(|s| !s.newest.is_empty()) {
            for kind in s.kinds.keys() {
                let core = core.clone();
                asked.push(async move {
                    let l = core
                        .hub_look_at(&r.id, kind, "van gogh", 1, "", Some(since))
                        .await;
                    (&r.id, kind, l)
                });
            }
        }
    }
    let mut silent = Vec::new();
    for (id, kind, l) in futures_util::future::join_all(asked).await {
        match l {
            Ok(l) if !l.is_empty() => {
                let first: Vec<_> = l.iter().take(3).map(|f| (&f.title, &f.by)).collect();
                println!("{id} {kind}: {} {first:?}", l.len());
            }
            other => silent.push(format!("{id} {kind}: {other:?}")),
        }
    }
    assert!(silent.is_empty(), "{silent:#?}");
}

/// The real sites: `cargo test -p prism-core --lib hub::tests::live -- --ignored --nocapture`
#[tokio::test]
#[ignore = "asks the internet"]
async fn live() {
    let (_dir, core) = core().await;
    let only = std::env::var("ADM_SOURCE").ok();
    let mut silent = Vec::new();
    for s in core.hub_sources() {
        if only
            .as_ref()
            .is_some_and(|o| !o.split(',').any(|o| o == s.id))
        {
            continue;
        }
        for &kind in &s.kinds {
            let word = match kind {
                "document" => "coffee",
                "program" => "vlc",
                "audio" if s.id == "librivox" => "dracula",
                _ => "moon",
            };
            let word = std::env::var("ADM_WORD").unwrap_or(word.into());
            let systems = if s.systems.is_empty() {
                vec![""]
            } else {
                s.systems.clone()
            };
            for system in systems {
                let start = std::time::Instant::now();
                match core.hub_search(&s.id, kind, &word, 1, system).await {
                    Ok(l) if !l.is_empty() => {
                        let took = start.elapsed().as_secs_f32();
                        if kind == "program" {
                            println!(
                                "   {:?}",
                                l.iter().take(8).map(|f| &f.title).collect::<Vec<_>>()
                            );
                        }
                        let f = &l[0];
                        let opened = core.hub_files(f).await;
                        let files = opened.as_ref().map(|o| o.files.clone()).unwrap_or_default();
                        let best = files.iter().find(|f| f.best);
                        println!(
                            "{} {kind} {system}: {} in {took:.1}s | {} {} | {} | {} | {:?} | thumb {} | files {} best {:?}",
                            s.id,
                            l.len(),
                            f.title,
                            f.version,
                            f.by,
                            f.year,
                            f.license
                                .as_ref()
                                .or(opened.as_ref().ok().and_then(|o| o.license.as_ref()))
                                .map(|l| &l.name),
                            !f.thumb.is_empty(),
                            files.len(),
                            best.map(|b| (
                                &b.name,
                                &b.arch,
                                b.size,
                                &b.url,
                                !b.checksum.is_empty()
                            ))
                        );
                        if best.is_none() && !(s.id == "github") {
                            silent.push(format!(
                                "{} {kind}: no best file ({:?})",
                                s.id,
                                opened.err()
                            ));
                        }
                    }
                    other => silent.push(format!("{} {kind}: {other:?}", s.id)),
                }
            }
        }
    }
    assert!(silent.is_empty(), "{silent:#?}");
}

/// A source learned from a page, as `learn` writes it.
fn page_source() -> Recipe {
    Recipe::parse(
        &json!({"id": "kitab", "name": "Kitab", "home": "https://kitab.example", "hosts": ["kitab.example"],
            "search": [{"kinds": {"document": ""}, "url": "https://kitab.example/?s={query}", "list": "entries",
                "item": {"title": "{title}", "by": "{by}", "note": "{note}", "thumb": "{thumb}", "page": "{link}", "files": "{link}"},
                "html": {"list": "ul > li", "title": "a", "link": "a", "word": "kitab"}}],
            "files": {"list": "files", "item": {"name": "{name}", "url": "{url}"}}})
        .to_string(),
    )
    .unwrap()
}

const FOUND_PAGE: &str = "<ul><li><a href=/w/1>ئۇيغۇر تارىخى</a><li><a href=/w/2>يول</a>
    <li><a href=https://elsewhere.example/w/3>باشقا بېكەت</a></ul>";

#[test]
fn a_web_page_gives_works_and_their_files() {
    let r = page_source();
    let s = &r.search[0];
    let at = Url::parse("https://kitab.example/?s=x").unwrap();
    let answer = page::read(FOUND_PAGE, &at, s.html.as_ref().unwrap());
    let found = read_results(&r, s, "document", &answer).unwrap();
    // A result on another site may not be asked, so it is none.
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].title, "ئۇيغۇر تارىخى");
    assert_eq!(found[0].files, "https://kitab.example/w/1");
    assert_eq!(found[0].page, found[0].files);
    assert!(found[0].license.is_none() && found[0].file.is_empty());
    let files = page::files(
        "<a href='https://files.example/k/%D8%AA.pdf'>x</a><a href=/b.epub>y</a>",
        &at,
    );
    let files = read_files(&r, "document", &files);
    assert_eq!(files.len(), 2);
    assert!(
        files
            .iter()
            .any(|f| f.url == "https://files.example/k/%D8%AA.pdf" && f.name == "ت.pdf")
    );
}

fn lesson(r: Recipe) -> Lesson {
    Lesson {
        recipe: r,
        examples: vec!["a".into()],
        files: true,
    }
}

#[tokio::test]
async fn a_learned_source_is_added_by_its_draft() {
    let (_dir, core) = core().await;
    assert!(core.hub_add_draft("nope").is_err());
    let l = core.keep_draft(lesson(page_source())).unwrap();
    assert!(!l.again && !l.local && l.source.page);
    // Nothing is added by looking.
    assert!(core.hub_has("https://kitab.example/w/1").is_none());
    core.hub_add_draft(&l.draft).unwrap();
    assert!(
        core.hub_add_draft(&l.draft).is_err(),
        "a draft is added once"
    );
    let has = core.hub_has("http://www.kitab.example/w/1").unwrap();
    assert!(has.added && has.on && has.browser.is_empty());
    assert!(!core.hub_has("https://archive.org/details/x").unwrap().added);
    assert!(
        core.hub_has("https://other.example/").is_none() && core.hub_has("about:blank").is_none()
    );
    // Written to a file and read back it is the same.
    let all = core.hub_export_sources().unwrap();
    assert_eq!(
        core.hub_read_sources(&all).unwrap()[0].recipe,
        core.hub_recipe("kitab").unwrap()
    );
}

#[tokio::test]
async fn teaching_again_changes_the_rule_and_nothing_else() {
    let (_dir, core) = core().await;
    let mut mine = page_source();
    mine.name = "كىتابلىرىم".into();
    mine.search[0].kinds = [("audio".to_string(), String::new())].into();
    core.hub_add_source(&serde_json::to_string(&mine).unwrap())
        .unwrap();
    core.hub_set_source("kitab", false).unwrap();
    let mut new = page_source();
    new.id = "kitab-example".into();
    new.search[0].html.as_mut().unwrap().list = "ol > li".into();
    let l = core.keep_draft(lesson(new)).unwrap();
    assert!(l.again);
    core.hub_add_draft(&l.draft).unwrap();
    let r = Recipe::parse(&core.hub_recipe("kitab").unwrap()).unwrap();
    assert_eq!(r.search[0].html.as_ref().unwrap().list, "ol > li");
    assert_eq!((r.name.as_str(), r.kinds()), ("كىتابلىرىم", vec!["audio"]));
    let mine: Vec<_> = core.hub_sources().into_iter().filter(|s| s.added).collect();
    assert_eq!(mine.len(), 1);
    assert!(!mine[0].on);
    // The list of one page is a source of its own beside the search.
    let mut list = page_source();
    list.search[0].url = "https://kitab.example/new".into();
    list.search[0].local = true;
    let l = core.keep_draft(lesson(list)).unwrap();
    assert!(!l.again && l.local && l.source.id != "kitab");
}

#[tokio::test]
async fn the_same_search_written_differently_is_taught_again() {
    let (_dir, core) = core().await;
    let mut mine = page_source();
    mine.search[0].url = "https://www.kitab.example/?s={query}&submit=Search".into();
    mine.hosts = vec!["kitab.example".into()];
    core.hub_add_source(&serde_json::to_string(&mine).unwrap())
        .unwrap();
    let l = core.keep_draft(lesson(page_source())).unwrap();
    assert!(l.again && l.source.id == "kitab");
    core.hub_add_draft(&l.draft).unwrap();
    let r = Recipe::parse(&core.hub_recipe("kitab").unwrap()).unwrap();
    assert_eq!(r.search[0].url, "https://kitab.example/?s={query}");
    assert_eq!(core.hub_sources().iter().filter(|s| s.added).count(), 1);
}

#[tokio::test]
async fn a_result_that_is_a_file_is_not_asked_for_files() {
    let (_dir, core) = core().await;
    let url = Url::parse("https://kitab.example/k/a.pdf").unwrap();
    let a = core.files_answer(&page_source(), &url).await.unwrap();
    assert_eq!(a["files"][0]["url"], url.as_str());
}

#[test]
fn a_page_read_a_moment_ago_is_not_asked_for_again() {
    let mut m = Memory::default();
    let url = |n: usize| Url::parse(&format!("https://kitab.example/{n}")).unwrap();
    for n in 0..PAGES + 2 {
        m.keep_page(&url(n), &(url(n), vec![n as u8]));
    }
    assert!(m.pages.len() == PAGES && m.page(&url(0)).is_none());
    assert_eq!(m.page(&url(5)).unwrap().1, [5]);
    m.pages[0].0 = Instant::now() - PAGE_FOR;
    let old = m.pages[0].1.clone();
    assert!(m.page(&old).is_none());
    m.keep_page(&url(99), &(url(99), vec![0; MAX_RECIPE * 4 + 1]));
    assert!(m.page(&url(99)).is_none());
}

/// A search somebody made is learned as one, though the page names feeds beside it.
#[tokio::test]
async fn a_search_goes_before_the_feeds_of_its_page() {
    let (_dir, core) = core().await;
    let row =
        |w: &str, n: usize| format!("<li><h2><a href='/w/{w}{n}'>{w} number {n}</a></h2></li>");
    let html = |w: &str| {
        let rows: String = (0..8).map(|n| row(w, n)).collect();
        format!(
            "<html><head><link rel=alternate type='application/rss+xml' title=News href=/rss></head>
             <body><main><ul class=found>{rows}</ul></main></body></html>"
        )
    };
    let at = |w: &str| Url::parse(&format!("https://kitab.example/?s={w}")).unwrap();
    // Everything it asks for has been read already: the site isn't needed.
    for w in ["tarix", "number", "2024", "the"] {
        core.0
            .hub
            .lock()
            .keep_page(&at(w), &(at(w), html(w).into_bytes()));
    }
    for n in 0..3 {
        for w in ["tarix", "number"] {
            let work = Url::parse(&format!("https://kitab.example/w/{w}{n}")).unwrap();
            let page = b"<main><a href=/k/a.pdf>PDF</a></main>".to_vec();
            core.0.hub.lock().keep_page(&work, &(work.clone(), page));
        }
    }
    let got = core
        .check_markup(at("tarix").as_str(), &at("tarix"), html("tarix").as_bytes())
        .await
        .unwrap();
    let Checked::Lists { offers } = got else {
        panic!("{got:?}")
    };
    assert_eq!(offers[0].examples[0], "tarix number 0");
}

#[tokio::test]
async fn a_browser_source_is_never_asked() {
    let (_dir, core) = core().await;
    let l = learn::in_browser("https://kitab.example/?s={query}").unwrap();
    let l = core.keep_draft(*l).unwrap();
    assert_eq!(l.source.browser, "https://kitab.example/?s={query}");
    // Only the words are left to fill in.
    let paged = learn::in_browser("https://a.example/?q={query}&page={page}&n={count}").unwrap();
    let paged = core.keep_draft(*paged).unwrap().source.browser;
    assert_eq!(
        paged,
        format!("https://a.example/?q={{query}}&page=1&n={}", recipe::PAGE)
    );
    core.hub_add_draft(&l.draft).unwrap();
    // An answer without waiting: nothing went out.
    let found = core
        .hub_search(&l.source.id, "document", "x", 1, "")
        .await
        .unwrap();
    assert!(found.is_empty());
    assert!(
        core.hub_try_source(&l.recipe, "x")
            .await
            .unwrap()
            .found
            .is_empty()
    );
}

#[tokio::test]
async fn searches_that_find_nothing_are_counted_by_their_words() {
    let (_dir, core) = core().await;
    let mut r = page_source();
    r.search[0].html.as_mut().unwrap().word = String::new();
    let misses = |id: &str| core.0.hub.lock().misses.get(id).map_or(0, HashSet::len);
    for w in ["a", "A", "b"] {
        core.watch_page(&r, &r.search[0], "document", w, false)
            .await;
    }
    assert_eq!(misses("kitab"), 2);
    core.watch_page(&r, &r.search[0], "document", "c", true)
        .await;
    assert_eq!(misses("kitab"), 0);
    // A list read whole that is empty has gone, whatever was looked for.
    r.search[0].local = true;
    core.watch_page(&r, &r.search[0], "document", "a", false)
        .await;
    assert!(core.0.hub.lock().changed.contains("kitab"));
}

#[tokio::test]
async fn files_of_a_site_are_fetched_under_the_name_its_pages_were() {
    let (_dir, core) = core().await;
    core.hub_add_source(&serde_json::to_string(&page_source()).unwrap())
        .unwrap();
    let file = FoundFile {
        name: "a.pdf".into(),
        url: "https://files.kitab.example/a.pdf".into(),
        ..Default::default()
    };
    let agent = |source: &str| {
        let found = Found {
            source: source.into(),
            kind: "document".into(),
            title: "A".into(),
            ..Default::default()
        };
        let i = core
            .hub_download(&found, std::slice::from_ref(&file), StartMode::Later)
            .unwrap()
            .remove(0);
        i.request.as_ref().unwrap()["user_agent"].clone()
    };
    assert_eq!(agent("kitab"), OWN_NAME);
    assert!(agent("gutenberg").is_null());
}

/// `ADM_SITES="https://a.example/ https://b.example/?s=word"`: what is learned there.
#[tokio::test]
#[ignore = "asks the internet"]
async fn by_site() {
    let (_dir, core) = core().await;
    for address in std::env::var("ADM_SITES")
        .unwrap_or_default()
        .split_whitespace()
    {
        let hint = Hint {
            address: address.into(),
            ..Hint::default()
        };
        let looked = core.hub_look(&hint).await;
        println!("\n#### {address}");
        let Ok(Looked::Found { offers }) = &looked else {
            println!("{looked:?}");
            continue;
        };
        for o in offers {
            println!("{:?} files={} {}", o.examples, o.files, o.recipe);
        }
        let l = &offers[0];
        core.hub_add_draft(&l.draft).unwrap();
        let word = Recipe::parse(&l.recipe).unwrap().search[0]
            .html
            .clone()
            .unwrap()
            .word;
        for page in 1..=2 {
            let found = core
                .hub_search(&l.source.id, l.source.kinds[0], &word, page, "")
                .await
                .unwrap();
            println!(
                "page {page}: {} {:?}",
                found.len(),
                found.first().map(|f| &f.title)
            );
            if let (1, Some(f)) = (page, found.first()) {
                println!("{:?}", core.hub_files(f).await.map(|o| o.files));
            }
        }
    }
}

#[test]
fn one_list_for_everything_needs_no_word() {
    assert_eq!(
        search_address("https://ayse.org/liste.json").as_deref(),
        Some("https://ayse.org/liste.json")
    );
    assert_eq!(
        search_address("https://a.org/ara?q=kedi").as_deref(),
        Some("https://a.org/ara?q={query}")
    );
    // Here a word was forgotten.
    assert_eq!(
        search_address("https://a.org/ara?q="),
        find::template("https://a.org/ara?q=")
    );
    assert_eq!(search_address("https://a.org/ara?sort=asc"), None);
}

mod addons {
    use super::*;
    use crate::addons::net::Reply;
    use crate::addons::net::tests::says;
    use crate::addons::package::{CODE, RECIPE};
    use crate::addons::tests::{card, core_with, install, packed};
    use serde_json::json;

    const CODED: &str = "
        export const search = async ({kind, words, page}) => {
            const r = (await adm.get('https://ornek.org/?q=' + words + '&p=' + page + '&k=' + kind)).json();
            return r.map(([id, title, files]) => ({id, title, files}));
        };
        export const files = async (work) => (await adm.get('https://ornek.org/' + work.id + '?' + work.title)).json();";

    fn listed(core: &Core) -> Option<SourceInfo> {
        core.hub_sources()
            .into_iter()
            .find(|s| s.id == "addon:ornek")
    }

    #[tokio::test]
    async fn an_add_on_is_a_source() {
        let (_dir, core, net) = core_with(|a| {
            says(&match a.url.path() {
                "/" => json!([["a", "Kedi", [{"url": "https://dosya.org/kedi.pdf"}]], ["b", "Köpek", null]]),
                "/b" => json!([{"url": "https://dosya.org/1.pdf"}, {"url": "https://dosya.org/2.epub"}]),
                p => panic!("{p}"),
            }
            .to_string())
        })
        .await;
        install(
            &core,
            &packed(&card("ornek", "1.0", &["ornek.org"]), (CODE, CODED)),
        );
        let info = listed(&core).unwrap();
        assert!(info.on && !info.added && info.addon == "ornek");
        assert_eq!(
            (info.name.as_str(), info.kinds),
            ("Örnek", vec!["document"])
        );
        let found = core
            .hub_search("addon:ornek", "document", "  kedi ", 2, "")
            .await
            .unwrap();
        assert_eq!(net.urls(), ["https://ornek.org/?q=kedi&p=2&k=document"]);
        assert_eq!(
            found.iter().map(|f| f.source.as_str()).collect::<Vec<_>>(),
            ["addon:ornek"; 2]
        );
        // The files that came with a work are not asked for again.
        let files = core.hub_files(&found[0]).await.unwrap().files;
        assert_eq!((files.len(), net.urls().len()), (1, 1));
        let files = core.hub_files(&found[1]).await.unwrap().files;
        assert_eq!(files.len(), 2);
        assert_eq!(net.urls()[1], "https://ornek.org/b?K%C3%B6pek");
        let item = &core
            .hub_download(&found[1], &files[..1], StartMode::Later)
            .unwrap()[0];
        assert_eq!(item.request.as_ref().unwrap()["user_agent"], OWN_NAME);
        assert!(item.file_name.starts_with("Köpek."), "{}", item.file_name);
    }

    #[tokio::test]
    async fn switched_off_in_discover_it_is_not_searched() {
        let (_dir, core, net) = core_with(|_| says("[]")).await;
        install(
            &core,
            &packed(&card("ornek", "1.0", &["ornek.org"]), (CODE, CODED)),
        );
        core.hub_set_source("addon:ornek", false).unwrap();
        assert!(!listed(&core).unwrap().on && core.addons()[0].on);
        assert!(
            core.hub_search("addon:ornek", "document", "kedi", 1, "")
                .await
                .unwrap()
                .is_empty()
        );
        assert!(net.urls().is_empty());
        // Installed again after it was removed, it is on.
        core.addon_remove("ornek").unwrap();
        install(
            &core,
            &packed(&card("ornek", "1.0", &["ornek.org"]), (CODE, CODED)),
        );
        assert!(listed(&core).unwrap().on);
    }

    #[tokio::test]
    async fn an_add_on_that_is_off_is_no_source() {
        let (_dir, core, net) = core_with(|_| says("[]")).await;
        install(
            &core,
            &packed(&card("ornek", "1.0", &["ornek.org"]), (CODE, CODED)),
        );
        core.addon_set("ornek", false).unwrap();
        assert!(listed(&core).is_none());
        assert!(
            core.hub_search("addon:ornek", "document", "kedi", 1, "")
                .await
                .is_err()
        );
        assert!(net.urls().is_empty());
    }

    #[tokio::test]
    async fn kinds_it_does_not_have_are_not_asked() {
        let (_dir, core, net) = core_with(|_| says("[]")).await;
        install(
            &core,
            &packed(&card("ornek", "1.0", &["ornek.org"]), (CODE, CODED)),
        );
        assert!(
            core.hub_search("addon:ornek", "video", "kedi", 1, "")
                .await
                .unwrap()
                .is_empty()
        );
        assert!(net.urls().is_empty());
    }

    #[tokio::test]
    async fn a_recipe_package_goes_through_the_strict_door() {
        let (_dir, core, net) = core_with(|a| match a.url.query() {
            Some("q=kedi") => says(&json!({"r": [
                {"t": "Kedi", "u": "https://dosya.org/kedi.pdf", "i": "https://takip.org/1.jpg"},
                {"t": "Kur", "u": "https://dosya.org/kur.dmg", "i": ""},
                {"t": "Resimli", "u": "https://dosya.org/b.pdf", "i": "https://ornek.org/1.jpg"},
            ]}).to_string()),
            Some("q=kapali") => Reply { status: 403, ..Default::default() },
            _ => Reply { status: 302, headers: [("location".to_string(), "https://192.168.1.1/".to_string())].into(), ..Default::default() },
        })
        .await;
        let recipe = r#"{"id":"ornek","name":"Örnek","home":"https://ornek.org","hosts":["ornek.org"],
          "search":[{"kinds":{"document":""},"url":"https://ornek.org/?q={query}","list":"r","item":{"title":"{t}","file":"{u}","thumb":"{i}"}}]}"#;
        install(
            &core,
            &packed(&card("ornek", "1.0", &["ornek.org"]), (RECIPE, recipe)),
        );
        assert_eq!(listed(&core).unwrap().addon, "ornek");
        let search = async |q: &str| core.hub_search("addon:ornek", "document", q, 1, "").await;
        let found = search("kedi").await.unwrap();
        assert_eq!(
            found
                .iter()
                .map(|f| (f.title.as_str(), f.thumb.as_str()))
                .collect::<Vec<_>>(),
            [("Kedi", ""), ("Resimli", "https://ornek.org/1.jpg")]
        );
        assert_eq!(found[0].source, "addon:ornek");
        assert_eq!(
            core.hub_files(&found[0]).await.unwrap().files[0].url,
            "https://dosya.org/kedi.pdf"
        );
        assert_eq!(search("kapali").await.unwrap_err().to_string(), CLOSED);
        assert!(search("ev").await.is_err());
        assert_eq!(net.urls().len(), 3);
    }
}
