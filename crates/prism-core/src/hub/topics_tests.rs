use std::sync::Arc;

use parking_lot::Mutex;
use serde_json::{Value, json};

use super::*;
use crate::addons::net::Reply;
use crate::addons::net::tests::{Made, says as answers};
use crate::addons::package::{CODE, RECIPE};
use crate::addons::tests::{card, core_at, core_with, install, packed};

/// What the made-up sites have, by host: works, or a status when the site doesn't answer.
type Sites = Arc<Mutex<BTreeMap<String, Result<Vec<Value>, u16>>>>;

struct World {
    _dir: tempfile::TempDir,
    core: Core,
    net: Arc<Made>,
    sites: Sites,
}

/// A work with a file of 1 MB; a maker, so that its name counts everywhere.
fn work(n: &str) -> Value {
    json!({"t": format!("Kedi {n}"), "b": "Ayşe", "u": format!("https://dosya.invalid/{n}.pdf"), "s": 1_000_000})
}

fn works(names: &[&str]) -> Vec<Value> {
    names.iter().map(|n| work(n)).collect()
}

fn with(mut v: Value, change: Value) -> Value {
    for (k, x) in change.as_object().unwrap() {
        v[k] = x.clone();
    }
    v
}

fn recipe(id: &str, search: Value) -> String {
    let mut s = json!({"kinds": {"document": ""}, "url": format!("https://{id}.org/?q={{query}}"), "list": "r",
        "item": {"title": "{t}", "by": "{b}", "file": "{u}", "size": "{s}", "license": "{l}"}});
    for (k, v) in search.as_object().unwrap() {
        s[k] = v.clone();
    }
    json!({"id": id, "name": "Örnek", "home": "https://ornek.org", "hosts": [format!("{id}.org")], "search": [s]})
        .to_string()
}

fn newest(id: &str) -> Value {
    json!({"newest": format!("https://{id}.org/new?q={{query}}&p={{page}}")})
}

fn add(core: &Core, id: &str, search: Value) {
    let card = card(id, "1.0", &[&format!("{id}.org")]);
    install(core, &packed(&card, (RECIPE, &recipe(id, search))));
}

/// Sites with ten works a page; the app's own sources are off.
async fn world() -> World {
    let sites = Sites::default();
    let own = sites.clone();
    let (dir, core, net) = core_with(move |a| {
        let host = a.url.host_str().unwrap().trim_end_matches(".org");
        let q = |name| {
            a.url
                .query_pairs()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.into_owned())
        };
        let page: usize = q("p").and_then(|p| p.parse().ok()).unwrap_or(1);
        match own.lock().get(host) {
            Some(Ok(l)) => {
                let l: Vec<_> = l.iter().skip((page - 1) * 10).take(10).collect();
                answers(&json!({ "r": l }).to_string())
            }
            Some(Err(status)) => Reply {
                status: *status,
                ..Default::default()
            },
            None => panic!("{host} isn't asked"),
        }
    })
    .await;
    let off: Vec<_> = core.hub_sources().into_iter().map(|s| s.id).collect();
    // Nothing of a test ends up among the user's own files.
    let folder = dir.path().join("files");
    core.update_settings(&json!({"hub": {"off": off}, "downloads": {"defaultDir": folder}}))
        .unwrap();
    World {
        _dir: dir,
        core,
        net,
        sites,
    }
}

impl World {
    /// With one source, "bir", that lists the newest first.
    async fn sorted(first: &[&str]) -> (World, String) {
        let w = world().await;
        add(&w.core, "bir", newest("bir"));
        w.has("bir", works(first));
        let id = w.follow(TopicRequest::default()).await;
        (w, id)
    }

    fn has(&self, site: &str, works: Vec<Value>) {
        self.sites.lock().insert(site.into(), Ok(works));
    }

    fn fails(&self, site: &str, status: u16) {
        self.sites.lock().insert(site.into(), Err(status));
    }

    /// Follows "kedi"; returns after the first look.
    async fn follow(&self, r: TopicRequest) -> String {
        let r = TopicRequest {
            words: " Kedi ".into(),
            kind: "document".into(),
            per_day: if r.per_day == 0 { 3 } else { r.per_day },
            max_bytes: if r.max_bytes == 0 {
                2_000_000
            } else {
                r.max_bytes
            },
            ..r
        };
        let id = self.core.follow_topic(r).unwrap().id;
        while self.info(&id).looking {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        id
    }

    fn info(&self, id: &str) -> TopicInfo {
        let mut all = self.core.topics().into_iter();
        all.find(|t| t.id == id).unwrap()
    }

    async fn look(&self, id: &str) -> (usize, usize) {
        let c = self.core.check_topic(id).await.unwrap();
        (c.taken, c.waiting)
    }

    fn downloads(&self) -> Vec<String> {
        let st = self.core.0.state.lock();
        let mut all: Vec<_> = st.items.values().map(|i| i.file_name.clone()).collect();
        all.sort();
        all
    }

    fn waiting(&self, id: &str) -> Vec<(String, String)> {
        let w = self.info(id).waiting.into_iter();
        w.map(|w| (w.found.title, w.why)).collect()
    }

    fn state(&self, id: &str, source: &str) -> &'static str {
        let source = format!("addon:{source}");
        let mut all = self.info(id).sources.into_iter();
        all.find(|s| s.id == source).unwrap().state
    }
}

fn pair(a: &str, b: &str) -> (String, String) {
    (a.into(), b.into())
}

#[tokio::test]
async fn the_first_look_takes_nothing() {
    let (w, id) = World::sorted(&["b", "a"]).await;
    let t = w.info(&id);
    assert_eq!((t.words.as_str(), t.taken, t.paused), ("Kedi", 0, false));
    assert!(t.checked_at.is_some() && t.waiting.is_empty());
    assert_eq!(w.state(&id, "bir"), "on");
    assert!(w.downloads().is_empty());
    assert_eq!(w.net.urls(), ["https://bir.org/new?q=Kedi&p=1"]);
}

#[tokio::test]
async fn a_new_work_comes_once() {
    let (w, id) = World::sorted(&["b", "a"]).await;
    w.has("bir", works(&["c", "b", "a"]));
    assert_eq!(w.look(&id).await, (1, 0));
    assert_eq!(w.look(&id).await, (0, 0));
    assert_eq!(w.downloads(), ["Kedi c.pdf"]);
    let t = w.info(&id);
    assert_eq!((t.taken, t.last_title.as_deref()), (1, Some("Kedi c")));
    // Thrown away, it stays away.
    let all: Vec<_> = w.core.0.state.lock().items.keys().cloned().collect();
    w.core.0.state.lock().items.clear();
    assert_eq!(all.len(), 1);
    assert_eq!(w.look(&id).await, (0, 0));
}

#[tokio::test]
async fn a_topic_with_nothing_yet_brings_the_first_work() {
    let (w, id) = World::sorted(&[]).await;
    w.has("bir", works(&["a"]));
    assert_eq!(w.look(&id).await, (1, 0));
}

#[tokio::test]
async fn a_deleted_work_makes_nothing_new() {
    let (w, id) = World::sorted(&["d", "c", "b"]).await;
    // "c" is gone, and "a", which nobody saw, moves up.
    w.has("bir", works(&["d", "b", "a"]));
    assert_eq!(w.look(&id).await, (0, 0));
    // One that comes in between the others is new.
    w.has("bir", works(&["d", "x", "b", "a"]));
    assert_eq!(w.look(&id).await, (1, 0));
    assert_eq!(w.downloads(), ["Kedi x.pdf"]);
}

#[tokio::test]
async fn it_looks_back_until_it_knows_something() {
    let (w, id) = World::sorted(&["a"]).await;
    let many: Vec<String> = (0..15)
        .map(|n| format!("n{n}"))
        .chain(["a".into()])
        .collect();
    w.has("bir", many.iter().map(|n| work(n)).collect());
    assert_eq!(w.look(&id).await, (3, 12));
    // The first look, and two pages.
    assert_eq!(w.net.urls().len(), 3);
}

#[tokio::test]
async fn works_without_the_words_stay_away() {
    let (w, id) = World::sorted(&["a"]).await;
    let other = with(work("köpek"), json!({"t": "Köpekler"}));
    w.has("bir", [vec![other], works(&["b", "a"])].concat());
    assert_eq!(w.look(&id).await, (1, 0));
    assert_eq!(w.downloads(), ["Kedi b.pdf"]);
}

#[tokio::test]
async fn more_than_the_day_allows_waits() {
    let (w, id) = World::sorted(&["a"]).await;
    w.has("bir", works(&["f", "e", "d", "c", "b", "a"]));
    assert_eq!(w.look(&id).await, (3, 2));
    assert_eq!(w.downloads(), ["Kedi d.pdf", "Kedi e.pdf", "Kedi f.pdf"]);
    assert_eq!(
        w.waiting(&id),
        [pair("Kedi c", "count"), pair("Kedi b", "count")]
    );
    w.has("bir", works(&["g", "f", "e", "d", "c", "b", "a"]));
    assert_eq!(w.look(&id).await, (0, 1));
    // A day later there is room again.
    w.core
        .with_topic(&id, |t| t.taken_at.iter_mut().for_each(|t| *t -= DAY));
    w.has("bir", works(&["h", "g", "f", "e", "d", "c", "b", "a"]));
    assert_eq!(w.look(&id).await, (1, 0));
}

#[tokio::test]
async fn too_large_or_of_unknown_size_waits() {
    let (w, id) = World::sorted(&["a"]).await;
    let large = with(work("büyük"), json!({"s": 2_000_001}));
    let unknown = with(work("boyutsuz"), json!({"s": null}));
    w.has("bir", [vec![large, unknown], works(&["a"])].concat());
    assert_eq!(w.look(&id).await, (0, 2));
    assert_eq!(
        w.waiting(&id),
        [pair("Kedi büyük", "size"), pair("Kedi boyutsuz", "unknown")]
    );
    // Without a limit nothing is asked.
    let max_bytes = Some(0);
    w.core.change_topic(
        &id,
        TopicChange {
            max_bytes,
            ..Default::default()
        },
    );
    let more = with(work("yeni"), json!({"s": null}));
    w.has("bir", [vec![more], works(&["a"])].concat());
    assert_eq!(w.look(&id).await, (1, 0));
}

#[tokio::test]
async fn a_waiting_work_is_taken_or_dropped() {
    let (w, id) = World::sorted(&["a"]).await;
    let large = |n: &str| with(work(n), json!({"s": 9_000_000}));
    let now = [vec![large("c"), large("b")], works(&["a"])].concat();
    w.has("bir", now.clone());
    assert_eq!(w.look(&id).await, (0, 2));
    let keys: Vec<_> = w.info(&id).waiting.into_iter().map(|w| w.key).collect();
    let (one, two) = tokio::join!(
        w.core.take_waiting(&id, &keys[0]),
        w.core.take_waiting(&id, &keys[0])
    );
    one.and(two).unwrap();
    w.core.drop_waiting(&id, &keys[1]);
    assert_eq!(w.downloads(), ["Kedi c.pdf"]);
    assert!(w.waiting(&id).is_empty());
    assert_eq!((w.look(&id).await, w.info(&id).taken), ((0, 0), 1));
}

#[tokio::test]
async fn the_same_work_of_two_sources_comes_once() {
    let w = world().await;
    for s in ["bir", "iki"] {
        add(&w.core, s, newest(s));
        w.has(s, works(&["a"]));
    }
    let id = w.follow(TopicRequest::default()).await;
    let copy = with(work("b"), json!({"u": "https://ayna.invalid/kedi-b.pdf"}));
    w.has("bir", works(&["b", "a"]));
    w.has("iki", [vec![copy.clone()], works(&["a"])].concat());
    assert_eq!(w.look(&id).await, (1, 0));
    // Nor later, nor for another topic that finds it.
    assert_eq!(w.look(&id).await, (0, 0));
    w.has("bir", works(&["a"]));
    w.has("iki", works(&["a"]));
    let r = TopicRequest {
        words: "Ayşe".into(),
        kind: "document".into(),
        per_day: 3,
        ..Default::default()
    };
    let other = w.core.follow_topic(r).unwrap().id;
    while w.info(&other).looking {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    w.has("bir", works(&["b", "a"]));
    assert_eq!(w.look(&other).await, (0, 0));
    assert_eq!(w.downloads().len(), 1);
}

#[tokio::test]
async fn one_of_the_same_name_from_its_source_waits() {
    let (w, id) = World::sorted(&["a"]).await;
    let other = |t: usize| {
        with(
            work("a"),
            json!({"u": format!("https://dosya.invalid/a{t}.pdf")}),
        )
    };
    w.has("bir", [vec![other(1)], works(&["a"])].concat());
    assert_eq!(w.look(&id).await, (0, 1));
    assert_eq!(w.waiting(&id), [pair("Kedi a", "name")]);
    let key = w.info(&id).waiting[0].key.clone();
    w.core.drop_waiting(&id, &key);
    assert_eq!(w.look(&id).await, (0, 0));
    // Put away or not, the next one is yet another work.
    w.has("bir", [vec![other(2), other(1)], works(&["a"])].concat());
    assert_eq!(w.look(&id).await, (0, 1));
}

#[tokio::test]
async fn changing_addresses_bring_nothing_twice() {
    let w = world().await;
    add(&w.core, "bir", newest("bir"));
    let signed = |t: usize, names: &[&str]| -> Vec<Value> {
        let one = |n: &&str| {
            with(
                work(n),
                json!({"b": "", "u": format!("https://dosya.invalid/{n}.pdf?imza={t}")}),
            )
        };
        names.iter().map(one).collect()
    };
    w.has("bir", signed(1, &["b", "a"]));
    let id = w.follow(TopicRequest::default()).await;
    w.has("bir", signed(2, &["b", "a"]));
    assert_eq!(w.look(&id).await, (0, 0));
    w.has("bir", signed(3, &["c", "b", "a"]));
    assert_eq!(w.look(&id).await, (1, 0));
    w.has("bir", signed(4, &["c", "b", "a"]));
    assert_eq!(w.look(&id).await, (0, 0));
}

#[tokio::test]
async fn changing_addresses_of_a_long_list_bring_nothing_old() {
    let w = world().await;
    add(&w.core, "bir", newest("bir"));
    let signed = |t: usize, from: usize| -> Vec<Value> {
        let one = |n: usize| {
            with(
                work(&n.to_string()),
                json!({"u": format!("https://dosya.invalid/{n}?imza={t}")}),
            )
        };
        (from..100).map(one).collect()
    };
    w.has("bir", signed(1, 2));
    let id = w.follow(TopicRequest::default()).await;
    w.has("bir", signed(2, 1));
    assert_eq!(w.look(&id).await, (1, 0));
    assert_eq!(w.look(&id).await, (0, 0));
}

#[test]
fn programs_never_come() {
    let file = |name: &str, best| FoundFile {
        name: name.into(),
        url: format!("https://dosya.invalid/{name}"),
        best,
        ..Default::default()
    };
    let names = |l: Vec<FoundFile>| {
        let l = wanted(l).unwrap().into_iter();
        l.map(|f| f.name).collect::<Vec<_>>()
    };
    assert!(wanted(vec![file("kur.dmg", true), file("kur.exe", true)]).is_none());
    assert_eq!(
        names(vec![
            file("a.pdf", true),
            file("a.txt", false),
            file("kur.exe", true)
        ]),
        ["a.pdf"]
    );
    // One whose sort nobody knows is the work.
    assert_eq!(names(vec![file("a.rar", false)]), ["a.rar"]);
    // None yet, or nobody knows which: it waits.
    assert!(
        names(vec![]).is_empty() && names(vec![file("a.x", false), file("b.x", false)]).is_empty()
    );
}

#[tokio::test]
async fn programs_have_no_topics() {
    let w = world().await;
    let ask = |words: &str, kind: &str| {
        w.core.follow_topic(TopicRequest {
            words: words.into(),
            kind: kind.into(),
            ..Default::default()
        })
    };
    assert!(ask("vlc", "program").is_err() && ask(" () ", "video").is_err());
    ask("Ay ışığı", "video").unwrap();
    assert_eq!(ask("ay IŞIĞI", "video").unwrap_err().to_string(), THERE);
    ask("Ay ışığı", "audio").unwrap();
}

#[tokio::test]
async fn only_what_may_be_used_commercially() {
    let w = world().await;
    add(&w.core, "bir", newest("bir"));
    w.has("bir", works(&["a"]));
    let r = TopicRequest {
        commercial: true,
        ..Default::default()
    };
    let id = w.follow(r).await;
    let licensed = |n: &str, l: &str| {
        with(
            work(n),
            json!({"l": format!("https://creativecommons.org/licenses/{l}/4.0/")}),
        )
    };
    let new = vec![licensed("nc", "by-nc"), licensed("by", "by"), work("yok")];
    w.has("bir", [new.clone(), works(&["a"])].concat());
    assert_eq!(w.look(&id).await, (1, 0));
    assert_eq!(w.downloads(), ["Kedi by.pdf"]);
    // Nor by way of the waiting list.
    w.core.with_topic(&id, |t| t.per_day = 1);
    let more = vec![licensed("nc2", "by-nc"), work("yok2")];
    w.has("bir", [more, new, works(&["a"])].concat());
    assert_eq!(w.look(&id).await, (0, 1));
    let key = w.info(&id).waiting[0].key.clone();
    let taken = w.core.take_waiting(&id, &key).await;
    assert_eq!(taken.unwrap_err().to_string(), NOT_FREE);
}

#[tokio::test]
async fn a_silent_source_holds_up_nobody_and_goes_on_later() {
    let w = world().await;
    for s in ["bir", "iki"] {
        add(&w.core, s, newest(s));
        w.has(s, works(&["a"]));
    }
    let id = w.follow(TopicRequest::default()).await;
    w.fails("bir", 500);
    w.has("iki", works(&["b", "a"]));
    assert_eq!(w.look(&id).await, (1, 0));
    assert_eq!(w.state(&id, "bir"), "on");
    w.core.with_topic(&id, |t| {
        let seen = t.sources.get_mut("addon:bir").unwrap();
        seen.silent_since = seen.silent_since.map(|t| t - DAY);
    });
    assert_eq!(w.state(&id, "bir"), "silent");
    w.has("bir", works(&["c", "a"]));
    assert_eq!(w.look(&id).await, (1, 0));
    assert_eq!(w.state(&id, "bir"), "on");
}

#[tokio::test]
async fn no_network_is_no_look() {
    let w = world().await;
    add(&w.core, "bir", newest("bir"));
    w.fails("bir", 500);
    let id = w.follow(TopicRequest::default()).await;
    let t = w.core.topic(&id).unwrap();
    assert!(t.checked_at.is_none() && t.next_at <= now_ms() + AGAIN);
    assert_eq!(w.state(&id, "bir"), "silent");
    // The first answer is the first look, however late it comes.
    w.has("bir", works(&["b", "a"]));
    assert_eq!(w.look(&id).await, (0, 0));
    let t = w.core.topic(&id).unwrap();
    assert!(t.checked_at.is_some() && t.next_at > now_ms() + 5 * HOUR);
    w.fails("bir", 500);
    assert!(w.core.check_topic(&id).await.is_err());
    assert_eq!(w.core.topic(&id).unwrap().checked_at, t.checked_at);
}

#[tokio::test]
async fn a_source_added_later_starts_with_a_look() {
    let (w, id) = World::sorted(&["a"]).await;
    add(&w.core, "iki", newest("iki"));
    assert_eq!(w.state(&id, "iki"), "new");
    w.has("iki", works(&["z", "y"]));
    assert_eq!(w.look(&id).await, (0, 0));
    w.has("iki", works(&["x", "z", "y"]));
    assert_eq!(w.look(&id).await, (1, 0));
}

#[tokio::test]
async fn an_edited_source_is_noted_again() {
    let (w, id) = World::sorted(&["a"]).await;
    let mut search = newest("bir");
    search["item"] =
        json!({"title": "{t}", "by": "{b}", "file": "{u}", "size": "{s}", "note": "{t}"});
    let card = card("bir", "1.1", &["bir.org"]);
    install(&w.core, &packed(&card, (RECIPE, &recipe("bir", search))));
    w.has("bir", works(&["z", "y"]));
    assert_eq!(w.look(&id).await, (0, 0));
    w.has("bir", works(&["x", "z", "y"]));
    assert_eq!(w.look(&id).await, (1, 0));
}

#[tokio::test]
async fn a_list_since_a_time_is_followed() {
    let w = world().await;
    add(
        &w.core,
        "bir",
        json!({"newest": "https://bir.org/new?since={since}"}),
    );
    w.fails("bir", 404);
    let id = w.follow(TopicRequest::default()).await;
    assert_eq!(w.state(&id, "bir"), "on");
    w.has("bir", works(&["b", "a"]));
    assert_eq!(w.look(&id).await, (2, 0));
    let asked = w.net.urls()[1]
        .split_once("since=")
        .unwrap()
        .1
        .parse::<i64>()
        .unwrap();
    let week = now_ms() / 1000 - 7 * 86400;
    assert!((week - 60..=week).contains(&asked), "{asked}");
}

#[tokio::test]
async fn an_unordered_source_is_followed_when_its_list_ends() {
    let w = world().await;
    let search = json!({"url": "https://bir.org/?q={query}&p={page}"});
    add(&w.core, "bir", search);
    let names: Vec<String> = (0..25).map(|n| n.to_string()).collect();
    let mut all: Vec<_> = names.iter().map(|n| work(n)).collect();
    w.has("bir", all.clone());
    let id = w.follow(TopicRequest::default()).await;
    assert_eq!((w.state(&id, "bir"), w.net.urls().len()), ("on", 4));
    // In another order nothing is new; the new one stands on the last page.
    all.reverse();
    all.push(work("yeni"));
    w.has("bir", all);
    assert_eq!(w.look(&id).await, (1, 0));
    assert_eq!(w.downloads(), ["Kedi yeni.pdf"]);
}

#[tokio::test]
async fn an_endless_unordered_source_is_blind() {
    let w = world().await;
    add(
        &w.core,
        "bir",
        json!({"url": "https://bir.org/?q={query}&p={page}"}),
    );
    add(&w.core, "iki", json!({}));
    let names: Vec<String> = (0..80).map(|n| n.to_string()).collect();
    for s in ["bir", "iki"] {
        w.has(s, names.iter().map(|n| work(n)).collect());
    }
    let id = w.follow(TopicRequest::default()).await;
    assert_eq!(
        (w.state(&id, "bir"), w.state(&id, "iki")),
        ("blind", "blind")
    );
    let asked = w.net.urls().len();
    assert_eq!(w.look(&id).await, (0, 0));
    // Nobody is asked in vain.
    assert_eq!(w.net.urls().len(), asked);
}

#[tokio::test]
async fn an_add_on_with_code_is_followed() {
    let w = world().await;
    let code = "export const search = async ({page}) => (await adm.get('https://kod.org/?p=' + page)).json().r
          .map((w) => ({id: w.t, title: w.t, by: w.b, files: [{url: w.u, size: w.s}]}));
        export const files = async () => [];";
    let card = card("kod", "1.0", &["kod.org"]);
    install(&w.core, &packed(&card, (CODE, code)));
    w.has("kod", works(&["b", "a"]));
    let id = w.follow(TopicRequest::default()).await;
    assert_eq!(w.state(&id, "kod"), "on");
    w.has("kod", works(&["b", "a", "c"]));
    assert_eq!(w.look(&id).await, (1, 0));
    assert_eq!(w.look(&id).await, (0, 0));
}

#[tokio::test]
async fn switched_off_meanwhile_nothing_is_noted() {
    let w = world().await;
    add(&w.core, "bir", newest("bir"));
    w.has("bir", works(&["a"]));
    w.core.hub_set_source("addon:bir", false).unwrap();
    let id = w.follow(TopicRequest::default()).await;
    assert!(w.info(&id).sources.is_empty() && w.net.urls().is_empty());
    let t = w.core.topic(&id).unwrap();
    let mut all = w.core.hub_sources().into_iter();
    let off = all.find(|s| s.id == "addon:bir").unwrap();
    assert!(w.core.topic_look(&t, &off).await.is_err());
    w.core.hub_set_source("addon:bir", true).unwrap();
    assert_eq!(w.look(&id).await, (0, 0));
}

#[tokio::test]
async fn paused_and_removed() {
    let (w, id) = World::sorted(&["a"]).await;
    let pause = |p| {
        let paused = Some(p);
        w.core.change_topic(
            &id,
            TopicChange {
                paused,
                ..Default::default()
            },
        )
    };
    pause(true);
    assert!(w.info(&id).paused);
    pause(false);
    // What came meanwhile is new.
    w.has("bir", works(&["b", "a"]));
    assert_eq!(w.look(&id).await, (1, 0));
    w.core.unfollow_topic(&id).unwrap();
    assert!(w.core.topics().is_empty() && w.core.0.db.topics().unwrap().is_empty());
    assert_eq!(w.look(&id).await, (0, 0));
    assert_eq!(w.downloads().len(), 1);
}

#[tokio::test]
async fn topics_are_there_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let topic = Topic {
        id: "t".into(),
        words: "kedi".into(),
        kind: "document".into(),
        looking: true,
        ..Default::default()
    };
    {
        let core = core_at(dir.path()).await;
        core.0.topics.lock().push(topic.clone());
        core.with_topic("t", |t| t.per_day = 5);
    }
    let core = core_at(dir.path()).await;
    let t = core.topic("t").unwrap();
    assert_eq!((t.per_day, t.looking), (5, false));
}

#[tokio::test]
async fn an_empty_first_answer_makes_nothing_new() {
    let (w, id) = World::sorted(&[]).await;
    let all: Vec<_> = (0..40).map(|n| work(&n.to_string())).collect();
    w.has("bir", all.clone());
    assert_eq!(w.look(&id).await, (0, 0));
    w.has("bir", [works(&["yeni"]), all].concat());
    assert_eq!(w.look(&id).await, (1, 0));
}

#[tokio::test]
async fn the_newest_of_many_wait_first() {
    let (w, id) = World::sorted(&["a"]).await;
    w.core.with_topic(&id, |t| t.per_day = 1);
    let new: Vec<_> = (0..29).map(|n| work(&n.to_string())).collect();
    w.has("bir", new.clone());
    w.look(&id).await;
    let more: Vec<_> = (100..129).map(|n| work(&n.to_string())).collect();
    w.has("bir", [more, new].concat());
    w.look(&id).await;
    let all = w.waiting(&id);
    assert_eq!(
        (all.len(), all[0].0.as_str(), all[29].0.as_str()),
        (50, "Kedi 100", "Kedi 1")
    );
}

#[tokio::test]
async fn closing_adm_loses_no_work() {
    let (w, id) = World::sorted(&["a"]).await;
    w.has("bir", works(&["c", "b", "a"]));
    // The sources were asked, and ADM is closed before anything is downloaded.
    w.core.look(&id).await.unwrap();
    assert!(w.downloads().is_empty());
    w.core.load_topics();
    assert_eq!(w.core.topic(&id).unwrap().next_at, 0);
    assert_eq!(w.look(&id).await, (2, 0));
    assert_eq!(w.look(&id).await, (0, 0));
}

#[tokio::test]
async fn paused_while_it_looks_it_goes_on_later() {
    let (w, id) = World::sorted(&["a"]).await;
    w.has("bir", works(&["c", "b", "a"]));
    w.core.look(&id).await.unwrap();
    w.core.with_topic(&id, |t| t.paused = true);
    let mut came = Came::default();
    w.core.bring_all(&id, &mut came).await;
    let found = w.core.topic(&id).unwrap().arriving[0].found.clone();
    assert!(matches!(w.core.bring(&id, &found).await, Brought::Stopped));
    assert!(came == Came::default() && w.downloads().is_empty());
    let paused = Some(false);
    let c = TopicChange {
        paused,
        ..Default::default()
    };
    w.core.change_topic(&id, c);
    assert_eq!(w.core.topic(&id).unwrap().next_at, 0);
    assert_eq!(w.look(&id).await, (2, 0));
}

#[tokio::test]
async fn torrents_and_streams_wait() {
    let (w, id) = World::sorted(&["a"]).await;
    let leads =
        |n: &str, u: &str| with(work(n), json!({"u": format!("https://dosya.invalid/{u}")}));
    w.has(
        "bir",
        [
            vec![leads("t", "t.torrent"), leads("s", "s.m3u8?x=1")],
            works(&["a"]),
        ]
        .concat(),
    );
    assert_eq!(w.look(&id).await, (0, 2));
    assert_eq!(
        w.waiting(&id),
        [pair("Kedi t", "unknown"), pair("Kedi s", "unknown")]
    );
}

#[tokio::test]
async fn switched_off_and_on_it_starts_again() {
    let (w, id) = World::sorted(&["a"]).await;
    w.core.hub_set_source("addon:bir", false).unwrap();
    w.look(&id).await;
    w.core.hub_set_source("addon:bir", true).unwrap();
    w.has("bir", works(&["b", "a"]));
    assert_eq!(w.look(&id).await, (0, 0));
    w.has("bir", works(&["c", "b", "a"]));
    assert_eq!(w.look(&id).await, (1, 0));
}

#[tokio::test]
async fn a_list_that_is_searched_here_compares_whole_words() {
    let w = world().await;
    add(
        &w.core,
        "bir",
        json!({"url": "https://bir.org/all", "local": true}),
    );
    w.has("bir", works(&["a"]));
    let id = w.follow(TopicRequest::default()).await;
    let other = |n: &str, t: &str| with(work(n), json!({"t": t}));
    w.has(
        "bir",
        [
            vec![other("1", "Tekediler"), other("2", "KEDİ evi")],
            works(&["a"]),
        ]
        .concat(),
    );
    assert_eq!(w.look(&id).await, (1, 0));
    assert_eq!(w.downloads(), ["KEDİ evi.pdf"]);
}

#[tokio::test]
async fn what_was_downloaded_from_its_page_is_not_taken_again() {
    let (w, id) = World::sorted(&["a"]).await;
    let large = with(work("b"), json!({"s": 9_000_000}));
    w.has("bir", [vec![large], works(&["a"])].concat());
    assert_eq!(w.look(&id).await, (0, 1));
    let one = w.info(&id).waiting.remove(0);
    let files = w.core.hub_files(&one.found).await.unwrap().files;
    w.core
        .hub_download(&one.found, &files, StartMode::Later)
        .unwrap();
    w.core.take_waiting(&id, &one.key).await.unwrap();
    assert!(w.downloads().len() == 1 && w.waiting(&id).is_empty());
}

#[test]
fn accents_make_no_difference() {
    let f = |title: &str, by: &str| Found {
        title: title.into(),
        by: by.into(),
        ..Default::default()
    };
    assert!(says(&f("Lettres", "Paul Cézanne"), "", "cezanne"));
    assert!(says(&f("IŞIK", ""), "", "ışık") && !says(&f("Painting", ""), "", "ai"));
    assert_eq!(name(&f("Dvořák: No. 9", "X")), name(&f("dvorak no 9", "x")));
}

/// A real archive, a real file: `cargo test -p prism-core --lib a_real_work -- --ignored --nocapture`
#[tokio::test]
#[ignore = "asks the internet"]
async fn a_real_work_comes_once() {
    let dir = tempfile::tempdir().unwrap();
    let core = core_at(dir.path()).await;
    let folder = dir.path().join("files");
    let sources = core.hub_sources().into_iter().map(|s| s.id);
    let off: Vec<_> = sources.filter(|s| s != "arxiv" && s != "zenodo").collect();
    core.update_settings(&json!({"hub": {"off": off}, "downloads": {"defaultDir": folder}}))
        .unwrap();
    let r = TopicRequest {
        words: "neutrino".into(),
        kind: "document".into(),
        per_day: 1,
        max_bytes: 60_000_000,
        ..Default::default()
    };
    let id = core.follow_topic(r).unwrap().id;
    let looking = || core.topic(&id).unwrap().looking;
    while looking() {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let t = core.topic(&id).unwrap();
    for (s, seen) in &t.sources {
        println!(
            "{s}: {} known, silent {:?}",
            seen.known.len(),
            seen.silent_since
        );
    }
    assert!(core.0.state.lock().items.is_empty() && t.waiting.is_empty());
    assert_eq!(core.check_topic(&id).await.unwrap(), Came::default());
    // As if the newest two of arXiv weren't there the last time.
    let gone = 2;
    core.with_topic(&id, |t| {
        t.sources.get_mut("arxiv").unwrap().known.drain(..gone);
        t.names.clear();
    });
    let came = core.check_topic(&id).await.unwrap();
    println!(
        "{came:?} {:?}",
        core.topics()[0]
            .waiting
            .iter()
            .map(|w| &w.found.title)
            .collect::<Vec<_>>()
    );
    assert_eq!((came.taken, came.waiting), (1, 1));
    let item = || core.0.state.lock().items.values().next().cloned().unwrap();
    for _ in 0..600 {
        if item().finished_at.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let i = item();
    let file = std::fs::read(i.save_dir.join(&i.file_name)).unwrap();
    println!(
        "{} {} bytes, {:?}, {}",
        i.file_name,
        file.len(),
        i.size,
        i.description
    );
    assert!(file.starts_with(b"%PDF") && i.size == Some(file.len() as u64));
    assert_eq!(core.check_topic(&id).await.unwrap(), Came::default());
    assert_eq!(core.0.state.lock().items.len(), 1);
}
