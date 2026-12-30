//! A source of the hub as text: where to ask, and where in the answer the title, the picture,
//! the licence and the file are. A recipe runs nothing; it can only ask the sites it names.

use std::collections::BTreeMap;

use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::{Host, Url};

/// What can be searched for.
pub const KINDS: [&str; 5] = ["video", "picture", "audio", "document", "program"];

/// What a search's address may leave open.
const GAPS: [&str; 6] = ["query", "kind", "count", "page", "start", "offset"];
/// What the address of the newest works may leave open besides them.
const NEWEST_GAPS: [&str; 3] = ["all", "intitle", "since"];

/// How many results one page of a source has.
pub const PAGE: usize = 24;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Recipe {
    pub id: String,
    pub name: String,
    pub home: String,
    /// The licence of everything there, when the answers don't name one: its address or name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license_page: Option<String>,
    /// The only sites this recipe asks, with their subdomains.
    pub hosts: Vec<String>,
    pub search: Vec<Search>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Files>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Search {
    /// Which of [`KINDS`] this address finds, and the site's own word for it (`{kind}`).
    pub kinds: BTreeMap<String, String>,
    /// `{query}`, `{kind}`, `{count}`, `{page}` and `{start}` (from 1) and `{offset}` (from 0)
    /// are filled in.
    pub url: String,
    /// The same search with the newest works first, for followed topics. Besides the gaps of `url`
    /// it may have `{all}`, the words joined by AND, `{intitle}`, each as wikis look for it in
    /// titles, and `{since}`, a time in seconds: then it gives what came after it, in any order.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub newest: String,
    /// Where the list of results is.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub list: String,
    /// A number in each result that says its place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<String>,
    #[serde(default)]
    pub item: Item,
    /// Beginnings to leave out of a field ("File:").
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cut: BTreeMap<String, String>,
    /// The address gives everything there is, whatever is looked for: the words are compared
    /// here and never sent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local: bool,
    /// Results whose list of files has this in its address are left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skip: Vec<String>,
    /// The answer is a web page: how to read it as `{entries}`, which `list` and `item` then read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<Html>,
    /// The site lets no program in: the search is opened in the browser, and nothing is asked here.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub browser: bool,
}

/// Where a web page has its results, as CSS selectors; all but `list` are looked for in a result.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Html {
    pub list: String,
    pub title: String,
    pub link: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub thumb: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub by: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The address of the pages after the first, with `{query}` and `{page}`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub next: String,
    /// A word that found something when the source was learned, to tell a changed site from one
    /// that has nothing.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub word: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Item {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub by: String,
    /// What it is, in a sentence.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub year: String,
    /// The licence's address and name; either is enough.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub license: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub license_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub thumb: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub page: String,
    /// The file itself, or the address of the list of files.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub file: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub files: String,
    /// Where in the result its files are, when they came with it; [`Recipe::files`] reads them.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub inside: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub file_name: String,
    /// The sort of the file ("mp3"), when its address doesn't say.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub ending: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub size: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub seconds: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub millis: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub width: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub height: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Files {
    pub list: String,
    pub item: FileItem,
    /// What `item.original` says for a file as it was handed in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<String>,
    /// Files with this in their name are left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skip: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct FileItem {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub size: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub seconds: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub height: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub original: String,
    /// The file's sum, as "sha256:…".
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sum: String,
}

/// An address on the open internet: https, with a name and not a number, and not a name of this
/// computer or the home network.
pub fn open_address(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(url.host(), Some(Host::Domain(d)) if open_host(d))
}

fn open_host(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    const HOME: [&str; 8] = [
        "local",
        "localhost",
        "internal",
        "lan",
        "home",
        "arpa",
        "corp",
        "intranet",
    ];
    host.rsplit_once('.')
        .is_some_and(|(name, top)| !name.is_empty() && !HOME.contains(&top))
}

/// Whether an address is open and lies on one of these sites or their subdomains.
pub(crate) fn on_hosts(hosts: &[String], url: &Url) -> bool {
    open_address(url)
        && url.host_str().is_some_and(|h| {
            hosts.iter().any(|own| {
                // An address has "örnek.org" as "xn--rnek-4qa.org".
                let own = match Host::parse(own) {
                    Ok(Host::Domain(d)) => d,
                    _ => return false,
                };
                h == own
                    || h.strip_suffix(own.as_str())
                        .is_some_and(|r| r.ends_with('.'))
            })
        })
}

/// What a recipe and an add-on say about themselves in the same way: who they are and which
/// sites they ask.
pub(crate) fn check_card(id: &str, name: &str, home: &str, hosts: &[String]) -> Result<()> {
    ensure!(
        (2..=40).contains(&id.len())
            && id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
        "id: 2 to 40 of a-z, 0-9 and -"
    );
    let name = name.trim();
    ensure!(
        !name.is_empty() && name.chars().count() <= 60 && !name.chars().any(char::is_control),
        "name: 1 to 60 letters"
    );
    ensure!(
        Url::parse(home).is_ok_and(|u| open_address(&u)),
        "home: an https address"
    );
    ensure!(
        (1..=10).contains(&hosts.len())
            && hosts
                .iter()
                .all(|h| open_host(h)
                    && Host::parse(h).is_ok_and(|p| matches!(p, Host::Domain(_)))),
        "hosts: 1 to 10 names of sites"
    );
    Ok(())
}

impl Recipe {
    /// Whether the recipe may ask this address.
    pub fn may_ask(&self, url: &Url) -> bool {
        on_hosts(&self.hosts, url)
    }

    pub fn kinds(&self) -> Vec<&'static str> {
        KINDS
            .into_iter()
            .filter(|k| self.search.iter().any(|s| s.kinds.contains_key(*k)))
            .collect()
    }

    /// Reads and checks a recipe somebody wrote.
    pub fn parse(text: &str) -> Result<Recipe> {
        let mut r: Recipe = serde_json::from_str(text)?;
        for h in &mut r.hosts {
            *h = h.to_ascii_lowercase();
        }
        r.check()?;
        for s in &r.search {
            let next = s.html.as_ref().map_or("", |h| h.next.as_str());
            for (url, more) in [
                (s.url.as_str(), &[][..]),
                (next, &[]),
                (&s.newest, &NEWEST_GAPS),
            ] {
                let gaps = url.split('{').skip(1);
                for gap in gaps.filter_map(|g| g.split('}').next()) {
                    ensure!(
                        GAPS.contains(&gap) || more.contains(&gap),
                        "url: {{{gap}}} is not one of {}",
                        [&GAPS[..], more].concat().join(", ")
                    );
                }
            }
        }
        Ok(r)
    }

    pub fn check(&self) -> Result<()> {
        check_card(&self.id, &self.name, &self.home, &self.hosts)?;
        ensure!(!self.search.is_empty(), "search: at least one");
        for s in &self.search {
            ensure!(
                !s.kinds.is_empty() && s.kinds.keys().all(|k| KINDS.contains(&k.as_str())),
                "kinds: {}",
                KINDS.join(", ")
            );
            ensure!(
                s.url.contains("{query}") != s.local,
                "url: {{query}} is missing (or \"local\": true for an address that gives everything)"
            );
            ensure!(
                s.newest.is_empty()
                    || (!s.local && !s.browser)
                        && ["{query}", "{all}", "{intitle}", "{since}"]
                            .iter()
                            .any(|g| s.newest.contains(g)),
                "newest: {{query}}, {{all}}, {{intitle}} or {{since}} is missing"
            );
            let next = s.html.as_ref().map_or("", |h| h.next.as_str());
            for url in [s.url.as_str(), next, &s.newest]
                .into_iter()
                .filter(|u| !u.is_empty())
            {
                // With every gap filled the address must already be one of the named sites.
                let whole = fill(url, &|_| Some("x".into()), true);
                match Url::parse(&whole) {
                    Ok(u) if self.may_ask(&u) => {}
                    _ => bail!("url: not on one of the hosts: {url}"),
                }
            }
            if s.browser {
                ensure!(
                    s.html.is_none() && !s.local,
                    "browser: such a search is not read here"
                );
                continue;
            }
            if let Some(h) = &s.html {
                super::page::check(h)?;
                ensure!(
                    next.is_empty() || next.contains("{page}"),
                    "html.next: {{page}} is missing"
                );
            }
            ensure!(!s.item.title.is_empty(), "item.title is missing");
            ensure!(
                !s.item.file.is_empty()
                    || (self.files.is_some()
                        && !(s.item.files.is_empty() && s.item.inside.is_empty())),
                "item.file (or item.files or item.inside with files) is missing"
            );
        }
        Ok(())
    }
}

/// The value at `a.0.b` or `links.[rel=preview].href`.
pub fn at<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    let mut v = v;
    for part in path.split('.').filter(|p| !p.is_empty()) {
        v = if let Some((key, want)) = part
            .strip_prefix('[')
            .and_then(|p| p.strip_suffix(']'))
            .and_then(|p| p.split_once('='))
        {
            v.as_array()?
                .iter()
                .find(|i| i.get(key).and_then(Value::as_str) == Some(want))?
        } else if let Some(list) = v.as_array() {
            list.get(part.parse::<usize>().ok()?)?
        } else {
            v.get(part)?
        };
    }
    Some(v)
}

/// A value as text: numbers too, and a list as its words with commas.
pub fn text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        Value::Array(l) => Some(
            l.iter()
                .filter_map(text)
                .take(5)
                .collect::<Vec<_>>()
                .join(", "),
        ),
        _ => None,
    }
    .filter(|s| !s.is_empty())
}

/// Percent-encodes everything that means something in an address, `/` only with `slash`.
fn encode(s: &str, slash: bool) -> String {
    use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
    const KEEP: &AsciiSet = &NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'_')
        .remove(b'.')
        .remove(b'~');
    const PATH: &AsciiSet = &KEEP.remove(b'/');
    utf8_percent_encode(s, if slash { KEEP } else { PATH }).to_string()
}

/// Fills the `{gaps}` of a template. In an address, what goes between other text is encoded; an
/// address that is one gap alone stays as the site gave it. Empty when nothing was found.
pub fn fill(template: &str, value: &dyn Fn(&str) -> Option<String>, address: bool) -> String {
    let alone =
        template.starts_with('{') && template.ends_with('}') && template.matches('{').count() == 1;
    let mut out = String::new();
    let mut rest = template;
    let mut found = !template.contains('{');
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let Some(close) = rest[open..].find('}') else {
            return String::new();
        };
        match value(&rest[open + 1..open + close]) {
            Some(v) => {
                found = true;
                if address && !alone {
                    out.push_str(&encode(&v, false));
                } else {
                    out.push_str(&v);
                }
            }
            // An address with a hole in it leads nowhere.
            None if address => return String::new(),
            None => {}
        }
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    if found {
        out.trim().to_string()
    } else {
        String::new()
    }
}

/// The search that gives the newest works first, or those since a time; `None` when the source
/// has no such search.
pub fn newest(s: &Search, query: &str, since: i64) -> Option<Search> {
    if s.newest.is_empty() {
        return None;
    }
    let words: Vec<_> = query.split_whitespace().map(|w| encode(w, true)).collect();
    let titles: Vec<_> = words.iter().map(|w| format!("intitle%3A{w}")).collect();
    Some(Search {
        url: s
            .newest
            .replace("{all}", &words.join("%20AND%20"))
            .replace("{intitle}", &titles.join("%20"))
            .replace("{since}", &since.to_string()),
        ..s.clone()
    })
}

/// Whether every word begins a word of the text: "ai" isn't in "paint". Where words aren't kept
/// apart, as in Chinese, it may stand anywhere. Both are given in small letters.
pub fn has_words(text: &str, words: &str) -> bool {
    words.split_whitespace().all(|w| {
        let apart = w.chars().all(|c| c < '\u{e00}');
        text.match_indices(w).any(|(i, _)| {
            !apart
                || !text[..i]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_alphanumeric)
        })
    })
}

/// The search's address for these words.
pub fn search_url(s: &Search, kind: &str, query: &str, page: usize) -> Option<Url> {
    let site_kind = s.kinds.get(kind)?;
    let page = page.max(1);
    let url = match &s.html {
        // A page's list is whole; `matching` takes the pages of a local one.
        Some(h) if page > 1 && !s.local => Some(&h.next).filter(|n| !n.is_empty())?,
        _ => &s.url,
    };
    let filled = paged(url, page)
        .replace("{query}", &encode(query, true))
        .replace("{kind}", &encode(site_kind, true));
    Url::parse(&filled).ok()
}

/// A search address with its page filled in.
pub fn paged(url: &str, page: usize) -> String {
    url.replace("{count}", &PAGE.to_string())
        .replace("{page}", &page.to_string())
        .replace("{start}", &((page - 1) * PAGE + 1).to_string())
        .replace("{offset}", &((page - 1) * PAGE).to_string())
}

/// The words of a search without what the sites' own search languages would read as a command.
pub fn plain_words(query: &str) -> String {
    query
        .chars()
        .map(|c| {
            if c.is_control() || "()[]{}\":\\^~*?!+&|/<>=;,".contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect::<String>()
        .split_whitespace()
        .map(|w| w.trim_start_matches('-'))
        .filter(|w| !w.is_empty())
        .map(|w| match w {
            "AND" | "OR" | "NOT" | "TO" => w.to_lowercase(),
            _ => w.to_string(),
        })
        .take(20)
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn recipe(change: impl Fn(&mut Value)) -> Result<Recipe> {
        let mut v = json!({
            "id": "demo", "name": "Demo", "home": "https://demo.org", "hosts": ["demo.org"],
            "search": [{"kinds": {"video": "films"}, "url": "https://api.demo.org/?q={query}&t={kind}", "list": "r",
                        "item": {"title": "{t}", "file": "{u}"}}]
        });
        change(&mut v);
        Recipe::parse(&v.to_string())
    }

    #[test]
    fn a_recipe_only_asks_the_sites_it_names() {
        let r = recipe(|_| {}).unwrap();
        let may = |u: &str| r.may_ask(&Url::parse(u).unwrap());
        assert!(may("https://demo.org/a") && may("https://api.demo.org/a"));
        assert!(
            !may("https://evildemo.org/a")
                && !may("http://demo.org/a")
                && !may("https://demo.org.evil.net/")
        );
        assert!(!may("https://user:pw@demo.org/"));
        for url in [
            "https://other.org/?q={query}",
            "http://demo.org/?q={query}",
            "https://{kind}/?q={query}",
            "https://demo.org/",
            "https://demo.org@evil.net/?q={query}",
        ] {
            assert!(
                recipe(|v| v["search"][0]["url"] = json!(url)).is_err(),
                "{url}"
            );
        }
    }

    #[test]
    fn a_recipe_cannot_reach_the_home_network() {
        for host in [
            "localhost",
            "127.0.0.1",
            "printer.local",
            "router.lan",
            "nas",
            "[::1]",
            "com",
        ] {
            let r = recipe(|v| {
                v["hosts"] = json!([host]);
                v["search"][0]["url"] = json!(format!("https://{host}/?q={{query}}"));
            });
            assert!(r.is_err(), "{host}");
        }
    }

    #[test]
    fn a_broken_recipe_says_what_is_wrong() {
        let e = |c: fn(&mut Value)| recipe(c).unwrap_err().to_string();
        assert!(e(|v| v["id"] = json!("Bad Id")).starts_with("id:"));
        assert!(e(|v| v["search"][0]["kinds"] = json!({"game": "x"})).starts_with("kinds:"));
        assert!(e(|v| v["search"][0]["item"] = json!({"title": "{t}"})).contains("item.file"));
        assert!(
            e(|v| v["search"][0]["url"] = json!("https://demo.org/?q={query}&n={size}"))
                .contains("{size}")
        );
        assert!(e(|v| v["script"] = json!("x")).contains("unknown field"));
    }

    fn page_recipe(change: impl Fn(&mut Value)) -> Result<Recipe> {
        recipe(|v| {
            v["search"][0] = json!({"kinds": {"document": ""}, "url": "https://demo.org/?s={query}", "list": "entries",
                "item": {"title": "{title}", "page": "{link}", "files": "{link}"},
                "html": {"list": "ul.books > li", "title": "h2", "link": "h2 a", "next": "https://demo.org/page/{page}/?s={query}"}});
            v["files"] = json!({"list": "files", "item": {"name": "{name}", "url": "{url}"}});
            change(v);
        })
    }

    #[test]
    fn a_page_source_is_checked() {
        page_recipe(|_| {}).unwrap();
        for (key, bad) in [
            ("list", ""),
            ("title", ""),
            ("link", ""),
            ("list", "li >"),
            ("next", "https://other.org/{page}?s={query}"),
            ("next", "https://demo.org/2/?s={query}"),
            ("next", "https://demo.org/{page}/{size}"),
        ] {
            let r = page_recipe(|v| v["search"][0]["html"][key] = json!(bad));
            assert!(r.is_err(), "{key}: {bad}");
        }
        assert!(page_recipe(|v| v["search"][0]["browser"] = json!(true)).is_err());
    }

    #[test]
    fn newest_is_checked_like_the_search() {
        let with = |url: &str| recipe(|v| v["search"][0]["newest"] = json!(url));
        for url in [
            "https://demo.org/?q={query}&sort=new&p={page}",
            "https://demo.org/?q={all}",
            "https://demo.org/new?since={since}",
        ] {
            assert_eq!(with(url).unwrap().search[0].newest, url);
        }
        for url in [
            "https://other.org/?q={query}",
            "https://demo.org/new",
            "https://demo.org/?q={query}&n={size}",
        ] {
            assert!(with(url).is_err(), "{url}");
        }
        assert!(recipe(|v| v["search"][0]["url"] = json!("https://demo.org/?q={all}")).is_err());
    }

    #[test]
    fn newest_fills_all_and_since() {
        let s = |url: &str| {
            let r = recipe(|v| v["search"][0]["newest"] = json!(url)).unwrap();
            let s = newest(&r.search[0], "van gögh", 77).unwrap();
            search_url(&s, "video", "van gögh", 2).unwrap().to_string()
        };
        assert_eq!(
            s("https://demo.org/?q=t:({all})&p={page}&t={kind}"),
            "https://demo.org/?q=t:(van%20AND%20g%C3%B6gh)&p=2&t=films"
        );
        assert_eq!(
            s("https://demo.org/?q={intitle}%20x"),
            "https://demo.org/?q=intitle%3Avan%20intitle%3Ag%C3%B6gh%20x"
        );
        assert_eq!(
            s("https://demo.org/new?since={since}"),
            "https://demo.org/new?since=77"
        );
        assert!(newest(&recipe(|_| {}).unwrap().search[0], "x", 0).is_none());
    }

    #[test]
    fn words_begin_words() {
        assert!(has_words("vincent van gogh'un mektupları", "gogh van"));
        assert!(has_words("the ai act", "ai") && !has_words("paint", "ai"));
        assert!(has_words("中国人工智能发展", "人工智能"));
        assert!(!has_words("van der waals", "van gogh"));
        assert!(has_words("istanbul’da bir gün", "istanbul"));
    }

    #[test]
    fn a_browser_source_needs_no_list() {
        let r = recipe(|v| v["search"][0] = json!({"kinds": {"document": ""}, "url": "https://demo.org/?s={query}", "browser": true})).unwrap();
        assert!(r.search[0].browser);
        assert_eq!(
            Recipe::parse(&serde_json::to_string(&r).unwrap()).unwrap(),
            r
        );
    }

    #[test]
    fn later_pages_have_their_own_address() {
        let r = page_recipe(|_| {}).unwrap();
        let url = |n| search_url(&r.search[0], "document", "ئا x", n).map(String::from);
        assert_eq!(url(1).unwrap(), "https://demo.org/?s=%D8%A6%D8%A7%20x");
        assert_eq!(
            url(2).unwrap(),
            "https://demo.org/page/2/?s=%D8%A6%D8%A7%20x"
        );
        let r = page_recipe(|v| v["search"][0]["html"]["next"] = json!("")).unwrap();
        assert!(search_url(&r.search[0], "document", "x", 2).is_none());
    }

    #[test]
    fn old_recipes_are_written_as_before() {
        let s = serde_json::to_string(&recipe(|_| {}).unwrap()).unwrap();
        assert!(!s.contains("html") && !s.contains("browser"), "{s}");
    }

    #[test]
    fn templates_are_filled_from_the_answer() {
        let v = json!({"a": [{"n": "x y/z"}], "l": [{"rel": "self", "h": 1}, {"rel": "big", "h": 2}], "by": ["A", "B"]});
        let get = |p: &str| at(&v, p).and_then(text);
        assert_eq!(
            fill("https://d.org/{a.0.n}", &get, true),
            "https://d.org/x%20y/z"
        );
        assert_eq!(fill("{a.0.n}", &get, true), "x y/z");
        assert_eq!(fill("{l.[rel=big].h}", &get, false), "2");
        assert_eq!(fill("{by}", &get, false), "A, B");
        assert_eq!(fill("https://d.org/{none}", &get, true), "");
        assert_eq!(fill("{none} {by}", &get, false), "A, B");
    }

    #[test]
    fn words_are_not_read_as_commands() {
        assert_eq!(
            plain_words("  AC/DC (live) NOT \"title:x\" -now "),
            "AC DC live not title x now"
        );
        assert_eq!(plain_words("rock'n'roll İstanbul"), "rock'n'roll İstanbul");
    }
}
