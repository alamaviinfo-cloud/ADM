//! What an address somebody pasted is: a catalog, a feed, a search with JSON answers or a page
//! that names its feeds. Nothing here asks a site; `Core::hub_check_source` does.

use std::collections::{BTreeMap, HashMap};

use scraper::{Html, Selector};
use serde::Serialize;
use serde_json::Value;
use url::Url;

use super::recipe::{FileItem, Files, Item, Recipe, Search, text};
use super::{feed, pick, tidy};

/// A feed or catalog a page names.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Choice {
    pub name: String,
    pub url: String,
}

/// A list in a site's answer that may be its results.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Listed {
    pub path: String,
    pub count: usize,
    pub fields: Vec<Field>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Field {
    /// As a recipe writes it: `bibjson.author.0.name`.
    pub path: String,
    pub example: String,
}

/// How deep and how much of an answer is looked at.
const DEEP: usize = 6;
const MAX_LISTS: usize = 12;
const MAX_FIELDS: usize = 80;
const MAX_LINKS: usize = 200;
const MAX_PAGE: usize = 1024 * 1024;

/// The words sites use in their addresses for what is looked for.
const WORDS: [&str; 11] = [
    "q",
    "query",
    "search",
    "searchquery",
    "searchterm",
    "searchterms",
    "term",
    "terms",
    "keyword",
    "keywords",
    "lookfor",
];
/// These may as well name the one thing an address is about.
const WEAK_WORDS: [&str; 5] = ["s", "text", "title", "wd", "name"];

/// A search address with the word that was looked for, and the pages, as gaps. `None`: no word
/// can be told in it.
pub fn template(address: &str) -> Option<String> {
    with_gaps(address, &[&WORDS[..], &WEAK_WORDS].concat())
}

/// The same for a feed. One that isn't clearly a search is read whole: the words then stay here
/// instead of going to a site that can't do anything with them.
pub fn feed_template(address: &str) -> Option<String> {
    with_gaps(address, &WORDS)
}

/// The same for a web page, whose address names much else: only what sites call a search. Also
/// gives the word that was looked for.
pub fn page_template(address: &str) -> Option<(String, String)> {
    // The second page of the results: the search itself is the first.
    let address = regex::Regex::new(r"/page/\d+/?(\?)")
        .expect("a pattern")
        .replace(address, "/$1");
    let address = first_page(&address);
    let template = with_gaps(&address, &[&WORDS[..], &["s", "wd"]].concat())?;
    let name = template
        .split(['?', '&'])
        .find_map(|p| p.strip_suffix("={query}"))?;
    let url = Url::parse(&address).ok()?;
    let word = url
        .query_pairs()
        .find(|(k, _)| k == name)?
        .1
        .trim()
        .to_string();
    (!word.is_empty()).then_some((template, word))
}

/// The address without the number of a later page.
fn first_page(address: &str) -> String {
    let address = address.split('#').next().unwrap_or_default();
    let Some((path, query)) = address.split_once('?') else {
        return address.into();
    };
    let later = |p: &&str| {
        let (k, v) = p.split_once('=').unwrap_or((p, ""));
        let first = match bare(k).as_str() {
            "page" | "p" | "pg" | "paged" | "startpage" | "startindex" => 1,
            "start" | "offset" | "skip" => 0,
            _ => return false,
        };
        v.parse::<usize>().is_ok_and(|n| n > first)
    };
    let parts: Vec<&str> = query.split('&').filter(|p| !later(p)).collect();
    format!("{path}?{}", parts.join("&"))
}

/// The word an address looks for, when it is this search with its gap filled.
pub fn filled(template: &str, address: &Url) -> Option<String> {
    let (_, query) = template.split_once('?')?;
    let field = query.split('&').find_map(|p| p.strip_suffix("={query}"))?;
    let (field, _) = url::form_urlencoded::parse(field.as_bytes()).next()?;
    let at = Url::parse(template).ok()?;
    let place = |u: &Url| {
        let host = u.host_str().unwrap_or_default();
        let host = host.strip_prefix("www.").unwrap_or(host).to_string();
        (host, u.path().trim_end_matches('/').to_string())
    };
    if place(&at) != place(address) {
        return None;
    }
    let (_, word) = address.query_pairs().find(|(k, _)| *k == field)?;
    Some(word.trim().to_string()).filter(|w| !w.is_empty())
}

/// Whether two addresses are one search: the same field of the same page. What only one of them
/// has beside it ("submit=Go") makes no other search; what they say differently does.
pub fn same_search(a: &str, b: &str) -> bool {
    fn parts(t: &str) -> Option<(String, String, HashMap<&str, &str>)> {
        let (path, query) = t.split_once('?')?;
        let (_, path) = path.split_once("://")?;
        let path = path.strip_prefix("www.").unwrap_or(path);
        let mut field = None;
        let mut rest = HashMap::new();
        for p in query.split('&') {
            match p.split_once('=') {
                Some((k, "{query}")) => field = Some(k.to_ascii_lowercase()),
                // The pages are counted from what was open.
                Some((k, v)) if !v.contains('{') => _ = rest.insert(k, v),
                _ => {}
            }
        }
        Some((path.trim_end_matches('/').to_string(), field?, rest))
    }
    if a == b {
        return true;
    }
    let (Some(a), Some(b)) = (parts(a), parts(b)) else {
        return false;
    };
    let differs = a.2.iter().any(|(k, v)| b.2.get(k).is_some_and(|w| w != v));
    (a.0, a.1) == (b.0, b.1) && !differs
}

/// Whether a field of this name is one that words are typed into.
pub fn is_word(name: &str) -> bool {
    let name = bare(name);
    WORDS.contains(&name.as_str()) || matches!(name.as_str(), "s" | "wd" | "ara" | "suche")
}

/// "per-page", "per_page" and "perPage" are one word.
fn bare(name: &str) -> String {
    name.to_ascii_lowercase().replace(['-', '_'], "")
}

fn with_gaps(address: &str, words: &[&str]) -> Option<String> {
    let address = address.split('#').next()?;
    let marked = address.contains("{query}");
    let Some((path, query)) = address.split_once('?') else {
        return marked.then(|| address.into());
    };
    let parts: Vec<(&str, &str)> = query
        .split('&')
        .map(|p| p.split_once('=').unwrap_or((p, "")))
        .collect();
    let word = words
        .iter()
        .find_map(|w| {
            parts
                .iter()
                .position(|(k, v)| bare(k) == **w && !v.is_empty())
        })
        .filter(|_| !marked);
    if word.is_none() && !marked {
        return None;
    }
    let parts: Vec<String> = parts
        .iter()
        .enumerate()
        .map(|(i, (k, v))| {
            let gap = match (bare(k).as_str(), *v) {
                _ if Some(i) == word => "{query}",
                ("page" | "p" | "pg" | "startpage", "1") => "{page}",
                ("start" | "offset" | "from" | "skip", "0") => "{offset}",
                ("start" | "startindex", "1") => "{start}",
                (
                    "rows" | "limit" | "size" | "count" | "perpage" | "pagesize" | "maxresults"
                    | "hitsperpage",
                    n,
                ) if n.parse::<usize>().is_ok() => "{count}",
                (_, v) => v,
            };
            if v.is_empty() && !query.contains(&format!("{k}=")) {
                (*k).into()
            } else {
                format!("{k}={gap}")
            }
        })
        .collect();
    Some(format!("{path}?{}", parts.join("&")))
}

/// The lists in an answer, the likeliest results first.
pub fn lists(answer: &Value) -> Vec<Listed> {
    fn walk(v: &Value, path: &str, deep: usize, out: &mut Vec<Listed>) {
        if deep > DEEP || out.len() >= MAX_LISTS {
            return;
        }
        match v {
            Value::Array(l) if l.iter().any(Value::is_object) => {
                let mut fields = Vec::new();
                // Not every result has every field; a few of them together show most.
                for one in l.iter().take(5) {
                    read_fields(one, "", 0, &mut fields);
                }
                out.push(Listed {
                    path: path.into(),
                    count: l.len(),
                    fields,
                });
            }
            Value::Object(o) => {
                for (k, v) in o {
                    // A path is split at its dots.
                    if !k.contains(['.', '{', '}']) && !k.is_empty() {
                        walk(v, &dotted(path, k), deep + 1, out);
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(answer, "", 0, &mut out);
    out.retain(|l| !l.fields.is_empty());
    out.sort_by_key(|l| std::cmp::Reverse(l.count.min(10) * l.fields.len()));
    out
}

fn dotted(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.into()
    } else {
        format!("{path}.{key}")
    }
}

fn read_fields(v: &Value, path: &str, deep: usize, out: &mut Vec<Field>) {
    if deep > DEEP || out.len() >= MAX_FIELDS {
        return;
    }
    match v {
        Value::Object(o) => {
            for (k, v) in o {
                if !k.contains(['.', '{', '}']) && !k.is_empty() {
                    read_fields(v, &dotted(path, k), deep + 1, out);
                }
            }
        }
        Value::Array(l) if l.first().is_some_and(Value::is_object) => {
            read_fields(&l[0], &dotted(path, "0"), deep + 1, out);
        }
        // Several addresses in one field lead nowhere together; the first one is a file.
        Value::Array(l)
            if l.first()
                .and_then(Value::as_str)
                .is_some_and(|s| s.starts_with("http")) =>
        {
            read_fields(&l[0], &dotted(path, "0"), deep + 1, out);
        }
        v => {
            if let Some(example) = text(v)
                && !path.is_empty()
                && !out.iter().any(|f| f.path == path)
            {
                let example = if example.starts_with("http") {
                    example.chars().take(300).collect()
                } else {
                    tidy(&example).chars().take(140).collect()
                };
                out.push(Field {
                    path: path.into(),
                    example,
                });
            }
        }
    }
}

/// The feeds a page names, book catalogs first, and its search description.
pub fn page_links(html: &str, base: &Url) -> (Vec<Choice>, Option<Url>) {
    // They are at its beginning.
    let start: String = html.chars().take(MAX_PAGE).collect();
    let page = Html::parse_document(&start);
    let links = Selector::parse("link[rel][href]").expect("a selector");
    let mut feeds: Vec<(bool, Choice)> = Vec::new();
    let mut search = None;
    for l in page.select(&links).take(MAX_LINKS) {
        let a = |n: &str| l.value().attr(n).unwrap_or("").trim();
        let Ok(url) = base.join(a("href")) else {
            continue;
        };
        let kind = a("type").to_ascii_lowercase();
        let rel = a("rel").to_ascii_lowercase();
        if rel == "search" && kind.contains("opensearch") {
            search.get_or_insert(url);
        } else if rel.split_whitespace().any(|r| r == "alternate")
            && (kind.contains("atom+xml") || kind.contains("rss+xml"))
            && !feeds.iter().any(|(_, f)| f.url == url.as_str())
        {
            let name = Some(tidy(a("title")))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| url.path().to_string());
            let url = url.to_string();
            feeds.push((!kind.contains("opds"), Choice { name, url }));
        }
    }
    feeds.sort_by_key(|(plain, _)| *plain);
    let feeds = feeds.into_iter().take(20).map(|(_, f)| f).collect();
    (feeds, search)
}

/// Which kinds of works a feed has, by its files; books when it doesn't show any.
fn kinds(feed: &Value) -> BTreeMap<String, String> {
    let mut kinds: BTreeMap<String, String> = feed["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| pick::kind_of(f["name"].as_str()?))
        .map(|k| (k.to_string(), String::new()))
        .collect();
    if kinds.is_empty() {
        kinds.insert("document".into(), String::new());
    }
    kinds
}

/// The site's name as people know it, without the "www." and the "api.".
pub fn site(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    ["www.", "api.", "export.", "feeds.", "feed."]
        .iter()
        .find_map(|p| host.strip_prefix(p).filter(|h| h.contains('.')))
        .unwrap_or(&host)
        .to_string()
}

/// An id made of a site's name, not one of `taken`.
pub fn free_id(site: &str, taken: &[String]) -> String {
    let id: String = site
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() {
                c
            } else {
                '-'
            }
        })
        .take(34)
        .collect();
    let id = Some(id.trim_matches('-').to_string())
        .filter(|i| i.len() >= 2)
        .unwrap_or_else(|| "source".into());
    let is_free = |i: &String| !taken.contains(i);
    std::iter::once(id.clone())
        .chain((2..).map(|n| format!("{id}-{n}")))
        .find(is_free)
        .unwrap_or(id)
}

/// A recipe for a feed: `url` with gaps, or without any for one that is searched here.
pub fn feed_recipe(name: &str, url: &str, feed: &Value) -> Option<Recipe> {
    let at = Url::parse(&url.replace(['{', '}'], "")).ok()?;
    let host = at.host_str()?.to_ascii_lowercase();
    let name: String = tidy(name).chars().take(60).collect();
    Some(Recipe {
        id: free_id(&site(&at), &[]),
        name: if name.is_empty() { site(&at) } else { name },
        home: format!("https://{host}"),
        license: None,
        license_page: None,
        hosts: vec![host.strip_prefix("www.").unwrap_or(&host).to_string()],
        search: vec![Search {
            kinds: kinds(feed),
            url: url.into(),
            newest: String::new(),
            list: "entries".into(),
            sort: None,
            item: Item {
                title: "{title}".into(),
                by: "{by}".into(),
                year: "{date}".into(),
                license: "{license}".into(),
                license_name: "{rights}".into(),
                thumb: "{thumb}".into(),
                page: "{page}".into(),
                files: "{more}".into(),
                inside: "files".into(),
                seconds: "{seconds}".into(),
                ..Default::default()
            },
            cut: BTreeMap::new(),
            local: !url.contains("{query}"),
            skip: Vec::new(),
            html: None,
            browser: false,
        }],
        files: Some(Files {
            list: "files".into(),
            item: FileItem {
                name: "{name}".into(),
                url: "{url}".into(),
                size: "{size}".into(),
                seconds: "{seconds}".into(),
                ..Default::default()
            },
            original: None,
            skip: Vec::new(),
        }),
    })
}

/// Whether a feed shows entries and none of them leads to a file.
pub fn has_no_files(feed: &Value) -> bool {
    let empty = |v: &Value| v.as_str().unwrap_or_default().is_empty();
    let none = |v: &Value| v.as_array().is_none_or(Vec::is_empty);
    none(&feed["files"])
        && feed["entries"]
            .as_array()
            .is_some_and(|l| !l.is_empty() && l.iter().all(|e| empty(&e["more"])))
}

/// The parts of a catalog that has no works of its own, only other catalogs.
pub fn shelves(feed: &Value) -> Vec<Choice> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    if feed["files"].as_array().is_none_or(|f| !f.is_empty()) {
        return Vec::new();
    }
    feed["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|e| Choice {
            name: tidy(&text(&e["title"])),
            url: text(&e["more"]),
        })
        .filter(|c| !c.url.is_empty())
        .take(20)
        .collect()
}

/// Reads what an address answered as a feed, if it is one.
pub fn as_feed(body: &[u8], url: &Url) -> Option<Value> {
    feed::is_markup(body).then(|| feed::read(body, url))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_word_looked_for_becomes_a_gap() {
        let t = |a: &str| template(a).unwrap_or_default();
        assert_eq!(
            t("https://a.org/api?q=moon&page=1&limit=10"),
            "https://a.org/api?q={query}&page={page}&limit={count}"
        );
        assert_eq!(
            t("https://a.org/api?format=json&Query=old+moon&start=0#top"),
            "https://a.org/api?format=json&Query={query}&start={offset}"
        );
        assert_eq!(
            t("https://a.org/s?s=x&start_index=1&raw"),
            "https://a.org/s?s={query}&start_index={start}&raw"
        );
        // A page that isn't the first one stays: what it counts from can't be told.
        assert_eq!(
            t("https://a.org/?q=x&page=3"),
            "https://a.org/?q={query}&page=3"
        );
        assert_eq!(
            t("https://a.org/find/{query}/json"),
            "https://a.org/find/{query}/json"
        );
        assert_eq!(
            t("https://a.org/find/{query}?page=1&title=on"),
            "https://a.org/find/{query}?page={page}&title=on"
        );
        for none in [
            "https://a.org/api",
            "https://a.org/api?q=",
            "https://a.org/api?format=json",
        ] {
            assert_eq!(template(none), None, "{none}");
        }
    }

    #[test]
    fn a_later_page_of_the_results_is_the_search_all_the_same() {
        let t = |a: &str| page_template(a).unwrap_or_default();
        for later in [
            "page=2",
            "start=20",
            "offset=40",
            "paged=3",
            "startindex=11",
        ] {
            let (template, word) = t(&format!("https://a.org/?q=foo&{later}&x=1"));
            assert_eq!(template, "https://a.org/?q={query}&x=1", "{later}");
            assert_eq!(word, "foo");
        }
        assert_eq!(
            t("https://a.org/page/4/?s=foo#top").0,
            "https://a.org/?s={query}"
        );
        assert_eq!(
            t("https://a.org/?q=foo&page=1").0,
            "https://a.org/?q={query}&page={page}"
        );
        // A year is no page.
        assert!(t("https://a.org/?q=foo&from=2019").0.ends_with("from=2019"));
    }

    #[test]
    fn an_address_is_told_from_the_search_it_came_from() {
        let f = |t: &str, a: &str| filled(t, &Url::parse(a).unwrap());
        assert_eq!(
            f(
                "https://a.org/find?lang=tr&ara={query}",
                "https://www.a.org/find/?ara=eski+kitap"
            )
            .as_deref(),
            Some("eski kitap")
        );
        for other in [
            "https://a.org/?ara=x",
            "https://a.org/find?ara=",
            "https://b.org/find?ara=x",
        ] {
            assert_eq!(f("https://a.org/find?ara={query}", other), None, "{other}");
        }
    }

    #[test]
    fn one_search_is_told_from_another() {
        let s = |b: &str| same_search("https://www.a.org/?s={query}&submit=Go", b);
        assert!(s("https://a.org/?s={query}") && s("https://a.org?S={query}&page={page}"));
        for other in [
            "https://a.org/?s={query}&submit=Books",
            "https://a.org/?q={query}",
            "https://a.org/shop?s={query}",
            "https://b.org/?s={query}",
            "https://a.org/new",
        ] {
            assert!(!s(other), "{other}");
        }
    }

    #[test]
    fn a_feed_about_one_thing_is_no_search() {
        assert_eq!(feed_template("https://a.org/feed?name=history"), None);
        assert_eq!(
            feed_template("https://a.org/api?search_query=moon&max_results=5&per-page=9").unwrap(),
            "https://a.org/api?search_query={query}&max_results={count}&per-page={count}"
        );
    }

    #[test]
    fn of_several_addresses_the_first_is_a_field() {
        let l = lists(&json!([{"t": "x", "pdfs": ["https://b.org/1.pdf", "https://b.org/2.pdf"]}]));
        let pdf = l[0].fields.iter().find(|f| f.path == "pdfs.0").unwrap();
        assert_eq!(pdf.example, "https://b.org/1.pdf");
    }

    #[test]
    fn the_results_of_an_answer_come_first() {
        let work = |n: i64| {
            json!({"id": n, "bibjson": {"title": format!("<b>Coffee</b> {n}"), "author": [{"name": "A"}, {"name": "B"}],
                "tags": ["x", "y"], "link": [{"url": "https://a.org/1.pdf", "type": "fulltext"}]}, "a.b": 1})
        };
        let l = lists(
            &json!({"facets": [{"name": "x"}], "data": {"results": [work(1), work(2), work(3)]}, "total": 3}),
        );
        assert_eq!((l[0].path.as_str(), l[0].count), ("data.results", 3));
        let f = |p: &str| {
            l[0].fields
                .iter()
                .find(|f| f.path == p)
                .map(|f| f.example.as_str())
        };
        assert_eq!(f("bibjson.title"), Some("Coffee 1"));
        assert_eq!(f("bibjson.author.0.name"), Some("A"));
        assert_eq!(f("bibjson.tags"), Some("x, y"));
        assert_eq!(f("bibjson.link.0.url"), Some("https://a.org/1.pdf"));
        assert_eq!(f("a.b"), None);
        // The answer may be the list itself.
        assert_eq!(lists(&json!([{"t": "x"}]))[0].path, "");
        assert!(lists(&json!({"a": [1, 2], "b": "x"})).is_empty());
    }

    #[test]
    fn a_page_names_its_feeds() {
        let (feeds, search) = page_links(
            r#"<html><head><link rel="alternate" type="application/rss+xml" title="News" href="/rss">
               <link rel="alternate" type="application/atom+xml;profile=opds-catalog" title="Books" href="https://b.org/opds">
               <link rel="alternate" hreflang="de" href="/de"><link rel="stylesheet" href="/x.css">
               <link rel="search" type="application/opensearchdescription+xml" href="/osd.xml"></head></html>"#,
            &Url::parse("https://a.org/x/").unwrap(),
        );
        let feeds: Vec<_> = feeds
            .iter()
            .map(|f| (f.name.as_str(), f.url.as_str()))
            .collect();
        assert_eq!(
            feeds,
            [
                ("Books", "https://b.org/opds"),
                ("News", "https://a.org/rss")
            ]
        );
        assert_eq!(search.unwrap().as_str(), "https://a.org/osd.xml");
    }

    #[test]
    fn a_feed_becomes_a_valid_recipe() {
        let base = Url::parse("https://www.a.org/rss?id=1").unwrap();
        let feed = as_feed(
            br#"<rss><channel><title>Pod &amp; cast</title><item><title>One</title><enclosure url="/1.mp3" type="audio/mpeg"/></item></channel></rss>"#,
            &base,
        )
        .unwrap();
        let r = feed_recipe("Pod & cast", base.as_str(), &feed).unwrap();
        r.check().unwrap();
        assert_eq!(
            (r.name.as_str(), r.hosts[0].as_str()),
            ("Pod & cast", "a.org")
        );
        assert_eq!(r.kinds(), ["audio"]);
        assert!(r.search[0].local);
        let r = feed_recipe("", "https://api.a.org/{query}/x?p={page}", &feed).unwrap();
        r.check().unwrap();
        assert!(!r.search[0].local);
        assert_eq!(r.name, "a.org");
    }

    #[test]
    fn ids_are_made_of_the_site_and_free() {
        assert_eq!(
            site(&Url::parse("https://api.example.org/x").unwrap()),
            "example.org"
        );
        assert_eq!(free_id("example.org", &[]), "example-org");
        assert_eq!(
            free_id(
                "example.org",
                &["example-org".into(), "example-org-2".into()]
            ),
            "example-org-3"
        );
        assert_eq!(free_id("é", &[]), "source");
    }
}
