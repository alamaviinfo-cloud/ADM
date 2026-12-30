//! Learning a site somebody is on as a source: where its search is, and where the results are.
//! The site is asked as any program asks it, page after page and only a few times; when it says
//! no, that is its answer.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;

use anyhow::{Result, anyhow};
use url::Url;

use super::recipe::{
    FileItem, Files, Html, Item, Recipe, Search, open_address, plain_words, search_url,
};
use super::{BUSY, CLOSED, HOME, MISSING, NOT_A_SOURCE, SILENT, apart, find, page, pick};
use page::{FEW, Searched};

/// How often a site is asked while it is learned.
const MOST: usize = 8;
/// Of these, for looking at the works themselves.
const WORKS: usize = 3;
/// Addresses of a search that are tried.
const SEARCHES: usize = 2;
const EXAMPLES: usize = 4;

/// What is known about the site before it is asked.
#[derive(Debug, Clone, Default)]
pub struct Hint {
    pub address: String,
    /// The site's own search, as the browser sees it: addresses with `{query}`.
    pub searches: Vec<String>,
    /// The title of a result that was clicked on the page at `address`.
    pub link: Option<String>,
    /// The list on this page and no search.
    pub page_only: bool,
}

/// A source as it would be, and what it finds.
#[derive(Debug, Clone)]
pub struct Lesson {
    pub recipe: Recipe,
    pub examples: Vec<String>,
    /// Whether the works that were looked at have files.
    pub files: bool,
}

#[derive(Debug, Clone)]
pub enum Learned {
    /// The likeliest list first.
    Found(Vec<Lesson>),
    /// No search on the page; one has to be made by hand first.
    NoSearch,
    /// The search answers, but no list was found in it. `at`: a search to click a result on.
    NoList {
        at: String,
    },
    /// The site lets no program in, or draws its results in the browser: it can only be searched
    /// there.
    Closed(Box<Lesson>),
    Drawn(Box<Lesson>),
}

/// Asks the site, and counts.
struct Site<A> {
    ask: A,
    left: usize,
    seen: HashMap<String, (Url, String)>,
}

impl<A, F> Site<A>
where
    A: Fn(Url) -> F,
    F: Future<Output = Result<(Url, Vec<u8>)>>,
{
    async fn get(&mut self, url: &Url) -> Result<(Url, String)> {
        if let Some(known) = self.seen.get(url.as_str()) {
            return Ok(known.clone());
        }
        if self.left == 0 {
            return Err(anyhow!(SILENT));
        }
        self.left -= 1;
        let (from, body) = (self.ask)(url.clone()).await.inspect_err(|e| {
            // "Too often" is meant: nothing more is asked.
            if e.to_string() == BUSY {
                self.left = 0;
            }
        })?;
        let page = (from, page::decode(&body)?);
        self.seen.insert(url.to_string(), page.clone());
        Ok(page)
    }
}

fn open(address: &str) -> Result<Url> {
    let address = match address.split_once("://") {
        Some(("http" | "https", rest)) => format!("https://{rest}"),
        _ => return Err(anyhow!(NOT_A_SOURCE)),
    };
    let mut url = Url::parse(&address).map_err(|_| anyhow!(NOT_A_SOURCE))?;
    url.set_fragment(None);
    if open_address(&url) {
        Ok(url)
    } else {
        Err(anyhow!(HOME))
    }
}

fn host(url: &Url) -> String {
    let h = url.host_str().unwrap_or_default().to_ascii_lowercase();
    h.strip_prefix("www.").map(str::to_string).unwrap_or(h)
}

/// The search's address for a word, as the source will ask it.
fn asked(template: &str, word: &str) -> Result<Url> {
    let s = search(template, None, false);
    search_url(&s, "document", word, 1).ok_or_else(|| anyhow!(NOT_A_SOURCE))
}

fn search(url: &str, html: Option<Html>, browser: bool) -> Search {
    Search {
        kinds: BTreeMap::from([("document".into(), String::new())]),
        url: url.into(),
        newest: String::new(),
        list: if browser {
            String::new()
        } else {
            "entries".into()
        },
        sort: None,
        item: if browser {
            Item::default()
        } else {
            Item {
                title: "{title}".into(),
                by: "{by}".into(),
                note: "{note}".into(),
                thumb: "{thumb}".into(),
                page: "{link}".into(),
                files: "{link}".into(),
                ..Item::default()
            }
        },
        cut: BTreeMap::new(),
        local: !browser && !url.contains("{query}"),
        skip: Vec::new(),
        html,
        browser,
    }
}

fn recipe(url: &str, search: Search, hosts: Vec<String>) -> Result<Recipe> {
    let at = Url::parse(&url.replace(['{', '}'], "")).map_err(|_| anyhow!(NOT_A_SOURCE))?;
    let name = find::site(&at);
    let files = (!search.browser).then(|| Files {
        list: "files".into(),
        item: FileItem {
            name: "{name}".into(),
            url: "{url}".into(),
            ..FileItem::default()
        },
        original: None,
        skip: Vec::new(),
    });
    let r = Recipe {
        id: find::free_id(&name, &[]),
        name,
        home: format!("https://{}", at.host_str().unwrap_or_default()),
        license: None,
        license_page: None,
        hosts,
        search: vec![search],
        files,
    };
    r.check()?;
    Ok(r)
}

/// A source whose search opens in the browser.
pub fn in_browser(template: &str) -> Result<Box<Lesson>> {
    let at = asked(template, "x")?;
    let recipe = recipe(template, search(template, None, true), vec![host(&at)])?;
    Ok(Box::new(Lesson {
        recipe,
        examples: Vec::new(),
        files: false,
    }))
}

/// A page of a search with the word that was looked for.
type Page = (Url, String, String);

fn seen(p: &Page) -> Searched<'_> {
    Searched {
        url: &p.0,
        html: &p.1,
        word: &p.2,
    }
}

/// Addresses the browser named: only searches of the same site.
fn own_searches(hint: &Hint, at: &Url) -> Vec<String> {
    let fits = |t: &&String| {
        t.len() < 2000
            && t.contains("{query}")
            && asked(t, "x").is_ok_and(|u| open_address(&u) && page::related(&u, at))
    };
    hint.searches.iter().filter(fits).cloned().collect()
}

/// Finds out how a site is searched. `ask` gets one page of it.
pub async fn learn<A, F>(ask: A, hint: &Hint) -> Result<Learned>
where
    A: Fn(Url) -> F,
    F: Future<Output = Result<(Url, Vec<u8>)>>,
{
    let at = open(&hint.address)?;
    let mut site = Site {
        ask,
        left: MOST,
        seen: HashMap::new(),
    };
    let marked = hint.address.contains("{query}");
    let mut own = if marked {
        None
    } else {
        find::page_template(at.as_str())
    };
    let mut searches = own_searches(hint, &at);
    if marked {
        searches.insert(0, open(&hint.address).map(|_| hint.address.clone())?);
    }
    if hint.page_only {
        searches.clear();
    } else if let Some((template, _)) = &own {
        searches.retain(|s| s != template);
        searches.insert(0, template.clone());
    }

    // The page itself: for its words, and its search when the browser named none.
    let start = if marked { at.join("/")? } else { at.clone() };
    let first = match site.get(&start).await {
        Ok(p) => p,
        Err(e) if e.to_string() == CLOSED && !searches.is_empty() => {
            return Ok(Learned::Closed(in_browser(&searches[0])?));
        }
        // Only its address with a gap is known; the search may answer all the same.
        Err(e) if marked && e.to_string() == MISSING => (start.clone(), String::new()),
        Err(e) => return Err(e),
    };
    if hint.page_only {
        return page_list(site, first, hint).await;
    }
    let html = first.1.clone();
    let from = first.0.clone();
    let (in_page, words) =
        apart(move || (page::searches(&html, &from), page::words(&html))).await?;
    for s in in_page {
        if !searches.contains(&s) {
            searches.push(s);
        }
    }
    // A search whose field has a name nobody would guess is told by the site's own form.
    if own.is_none() && !marked {
        let known = |t: &String| find::filled(t, &at).map(|w| (t.clone(), w));
        own = searches.iter().find_map(known);
        if let Some((template, _)) = &own {
            searches.retain(|s| s != template);
            searches.insert(0, template.clone());
        }
    }
    let Some(best) = searches.first().cloned() else {
        return Ok(Learned::NoSearch);
    };

    let mut words: Vec<String> = words
        .into_iter()
        .map(|w| plain_words(&w))
        .filter(|w| !w.is_empty())
        .collect();
    if let Some((_, word)) = &own {
        words.retain(|w| w != word);
        words.insert(0, word.clone());
    }
    // A page that says little: words most sites know.
    for w in ["2024", "the", "a"] {
        words.push(w.into());
    }

    if let Some(link) = &hint.link {
        return taught(site, first, own, words, link, &best).await;
    }

    let mut answered = None;
    let tried = searches.len().min(SEARCHES);
    for (n, template) in searches.iter().take(SEARCHES).enumerate() {
        let mut pages: Vec<Page> = Vec::new();
        // Two pages can be compared; a third is for when no other address waits.
        let enough = if n + 1 < tried && own.is_none() { 2 } else { 3 };
        for word in &words {
            // What is left is for the works.
            if site.left <= WORKS || pages.len() == enough {
                break;
            }
            let url = asked(template, word)?;
            let (from, html) = match site.get(&url).await {
                Ok(p) => p,
                Err(e) if e.to_string() == CLOSED => {
                    return Ok(Learned::Closed(in_browser(template)?));
                }
                Err(e) if e.to_string() == BUSY => return Err(e),
                // How some sites say that they found nothing.
                Err(e) if e.to_string() == MISSING => continue,
                Err(_) => break,
            };
            answered.get_or_insert_with(|| url.to_string());
            let new: Page = (from, html, word.clone());
            for old in &pages {
                let (a, b) = (old.clone(), new.clone());
                let rules = apart(move || {
                    let next = page::next(seen(&a));
                    let mut rules = page::learn(seen(&a), seen(&b));
                    for r in &mut rules {
                        r.next = next.clone();
                        r.word = a.2.clone();
                    }
                    rules
                })
                .await?;
                if !rules.is_empty() {
                    return offers(site, template, old.clone(), rules).await;
                }
            }
            pages.push(new);
        }
    }
    Ok(match answered {
        Some(at) => Learned::NoList { at },
        None => Learned::NoList {
            at: asked(&best, &words[0])?.into(),
        },
    })
}

/// The list a clicked title is in.
async fn taught<A, F>(
    mut site: Site<A>,
    first: (Url, String),
    own: Option<(String, String)>,
    words: Vec<String>,
    link: &str,
    best: &str,
) -> Result<Learned>
where
    A: Fn(Url) -> F,
    F: Future<Output = Result<(Url, Vec<u8>)>>,
{
    let link = open(link)?;
    let Some((template, word)) = own else {
        // Clicked on a page that is no search: its list, which is then searched here.
        let p: Page = (first.0, first.1, String::new());
        let q = p.clone();
        return match apart(move || page::taught(seen(&q), &link)).await? {
            Some(rule) => offers(site, p.0.clone().as_str(), p, vec![rule]).await,
            None => Ok(Learned::Drawn(in_browser(best)?)),
        };
    };
    let p: Page = (first.0, first.1, word);
    let q = p.clone();
    let rule = apart(move || {
        let next = page::next(seen(&q));
        page::taught(seen(&q), &link).map(|r| Html {
            next,
            word: q.2.clone(),
            ..r
        })
    })
    .await?;
    let Some(rule) = rule else {
        return Ok(Learned::Drawn(in_browser(&template)?));
    };
    // The same list must be there for another word: else it isn't what the search finds.
    if let Some(other) = words.get(1)
        && let Ok((from, html)) = site.get(&asked(&template, other)?).await
    {
        let (r, a) = (rule.clone(), p.clone());
        let same = apart(move || {
            let (x, y) = (page::read(&a.1, &a.0, &r), page::read(&html, &from, &r));
            y["entries"].as_array().is_some_and(|l| l.len() >= FEW) && x == y
        })
        .await?;
        if same {
            return Ok(Learned::NoList { at: p.0.into() });
        }
    }
    offers(site, &template, p, vec![rule]).await
}

/// The list on the page alone.
async fn page_list<A, F>(site: Site<A>, first: (Url, String), hint: &Hint) -> Result<Learned>
where
    A: Fn(Url) -> F,
    F: Future<Output = Result<(Url, Vec<u8>)>>,
{
    let p: Page = (first.0, first.1, String::new());
    let q = p.clone();
    let link = hint.link.as_deref().map(open).transpose()?;
    let rules = apart(move || match link {
        Some(link) => page::taught(seen(&q), &link).into_iter().collect(),
        None => page::biggest(seen(&q)),
    })
    .await?;
    if rules.is_empty() {
        return Ok(Learned::NoList { at: p.0.into() });
    }
    let url = p.0.to_string();
    offers(site, &url, p, rules).await
}

/// The sources these rules make, with a look at a few of the first one's works.
async fn offers<A, F>(
    mut site: Site<A>,
    template: &str,
    page: Page,
    rules: Vec<Html>,
) -> Result<Learned>
where
    A: Fn(Url) -> F,
    F: Future<Output = Result<(Url, Vec<u8>)>>,
{
    let mut lessons = Vec::new();
    let mut kinds: Option<BTreeMap<String, String>> = None;
    for rule in rules {
        let (r, p) = (rule.clone(), page.clone());
        let found = apart(move || page::read(&p.1, &p.0, &r)).await?;
        let all: Vec<(String, Url)> = found["entries"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| {
                let link = Url::parse(e["link"].as_str()?).ok()?;
                Some((e["title"].as_str()?.to_string(), link))
            })
            .collect();
        // Where the search is, and where most of its results lead. A result elsewhere can't be
        // opened later, so it is none.
        let asked_at =
            Url::parse(&template.replace(['{', '}'], "")).map_err(|_| anyhow!(NOT_A_SOURCE))?;
        let mut hosts = vec![host(&asked_at)];
        let mut count: HashMap<String, usize> = HashMap::new();
        for (_, u) in &all {
            *count.entry(host(u)).or_default() += 1;
        }
        let mut near: Vec<(String, usize)> = count.into_iter().collect();
        near.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        for (h, n) in near {
            let under = |own: &String| h == *own || h.ends_with(&format!(".{own}"));
            if n * 2 > all.len() && !hosts.iter().any(under) {
                hosts.push(h);
            }
        }
        let mut recipe = recipe(template, search(template, Some(rule), false), hosts)?;
        let all: Vec<_> = all.into_iter().filter(|(_, u)| recipe.may_ask(u)).collect();
        if all.len() < FEW {
            continue;
        }
        if kinds.is_none() {
            let mut got = BTreeMap::new();
            for (_, u) in all.iter().take(WORKS) {
                let files = if let Some(file) = page::direct(u) {
                    file
                } else if let Ok((from, html)) = site.get(u).await {
                    apart(move || page::files(&html, &from)).await?
                } else {
                    continue;
                };
                let names = files["files"].as_array().into_iter().flatten();
                let kinds: HashSet<_> = names
                    .filter_map(|f| pick::kind_of(f["name"].as_str()?))
                    .collect();
                got.extend(kinds.into_iter().map(|k| (k.to_string(), String::new())));
            }
            kinds = Some(got);
        }
        let found_kinds = kinds.clone().unwrap_or_default();
        let files = !found_kinds.is_empty();
        if files {
            recipe.search[0].kinds = found_kinds;
        }
        lessons.push(Lesson {
            recipe,
            examples: all.into_iter().map(|(t, _)| t).take(EXAMPLES).collect(),
            files,
        });
    }
    Ok(if lessons.is_empty() {
        Learned::NoList { at: page.0.into() }
    } else {
        Learned::Found(lessons)
    })
}

#[cfg(test)]
#[path = "learn_tests.rs"]
mod tests;
