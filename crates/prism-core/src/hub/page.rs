//! Web pages with results, as the JSON a recipe reads: `{entries: [{title, link, thumb, by, note}]}`
//! for a list of works and `{files: [{name, url}]}` for the page of one. And finding out, from
//! two searches or from a result somebody clicked, where a page has that list. Nothing here asks
//! a site; [`super::learn`] does.

use std::collections::{HashMap, HashSet};

use anyhow::{Result, anyhow, ensure};
use scraper::{ElementRef, Html as Document, Node, Selector};
use serde_json::{Value, json};
use url::Url;

use super::recipe::Html;
use super::{SILENT, pick};

/// More results than this on one page aren't read.
const MAX_ROWS: usize = 500;
const MAX_FILES: usize = 500;
/// How many lists of a page are looked at closely, the most repeated first.
const MAX_LISTS: usize = 400;
/// Fewer results than this don't show what the list is.
pub const FEW: usize = 3;
/// The results that are looked at to tell what is what.
const SHOWN: usize = 12;
/// The result itself, where a selector is asked for.
const SELF: &str = ".";
/// The only thing about its place a selector may ask.
const NTH: &str = ":nth-child(";

/// A page larger than this, or with more in one another, would keep the computer busy for minutes.
/// Browsers draw nothing deeper than 512.
const MAX_PAGE: usize = 4 * 1024 * 1024;
const DEEPEST: usize = 1000;

/// How deep the elements of a page lie in one another, more or less: those that need no end
/// aren't counted.
fn depth(html: &str) -> usize {
    const ENDLESS: [&str; 34] = [
        "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param",
        "source", "track", "wbr", "p", "li", "dt", "dd", "tr", "td", "th", "thead", "tbody",
        "tfoot", "colgroup", "caption", "option", "optgroup", "rt", "rp", "html", "head", "body",
        "path",
    ];
    let (mut now, mut most) = (0usize, 0);
    // In a script "i<n" is no element.
    let mut code: Option<&str> = None;
    for tag in html.split('<').skip(1) {
        let is = |name: &str| {
            let start = tag.get(..name.len());
            start.is_some_and(|s| s.eq_ignore_ascii_case(name))
        };
        if let Some(end) = code {
            if is(end) {
                code = None;
            }
            continue;
        }
        code = [("script", "/script"), ("style", "/style")]
            .iter()
            .find(|(start, _)| is(start))
            .map(|(_, end)| *end);
        if code.is_some() {
            continue;
        }
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
            .take(20)
            .collect::<String>()
            .to_ascii_lowercase();
        if name.is_empty() || ENDLESS.contains(&name.as_str()) {
            continue;
        }
        if tag.starts_with('/') {
            now = now.saturating_sub(1);
        } else if !tag.split('>').next().is_some_and(|t| t.ends_with('/')) {
            now += 1;
            most = most.max(now);
        }
    }
    most
}

/// The text of a page in the encoding it says it has. One that nobody could read in time is none.
pub fn decode(body: &[u8]) -> Result<String> {
    ensure!(body.len() <= MAX_PAGE, SILENT);
    let start = String::from_utf8_lossy(&body[..body.len().min(4096)]).to_ascii_lowercase();
    let named = start.split("charset=").skip(1).find_map(|s| {
        let name: String = s
            .trim_start_matches(['"', '\''])
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || "-_".contains(*c))
            .collect();
        encoding_rs::Encoding::for_label(name.as_bytes())
    });
    let encoding = match std::str::from_utf8(body) {
        Ok(_) => encoding_rs::UTF_8,
        Err(_) => named.unwrap_or(encoding_rs::UTF_8),
    };
    let html = encoding.decode(body).0.into_owned();
    ensure!(depth(&html) <= DEEPEST, SILENT);
    Ok(html)
}

/// A selector as `learn` writes them. Those that look around in the page (`:has`) are for nobody.
fn selector(s: &str) -> Result<Selector> {
    let odd = s.replace(NTH, "").contains([':', ',']);
    ensure!(
        !s.is_empty() && s.len() <= 300 && !odd,
        "html: not a plain selector: {s}"
    );
    Selector::parse(s).map_err(|_| anyhow!("html: not a selector: {s}"))
}

/// Whether a rule can be read at all.
pub fn check(h: &Html) -> Result<()> {
    selector(&h.list)?;
    for (s, needed) in [
        (&h.title, true),
        (&h.link, true),
        (&h.thumb, false),
        (&h.by, false),
        (&h.note, false),
    ] {
        if (needed || !s.is_empty()) && s != SELF {
            selector(s)?;
        }
    }
    Ok(())
}

/// The words in an element, on one line and with the letters as they are.
fn words_in(e: ElementRef) -> String {
    let mut out = String::new();
    for n in e.descendants() {
        let Node::Text(t) = n.value() else { continue };
        let code = n.parent().is_some_and(|p| {
            p.value()
                .as_element()
                .is_some_and(|p| matches!(p.name(), "script" | "style" | "noscript" | "template"))
        });
        if code {
            continue;
        }
        out.push_str(t);
        out.push(' ');
        if out.len() > 4000 {
            break;
        }
    }
    let line: Vec<&str> = out.split_whitespace().collect();
    line.join(" ").chars().take(300).collect()
}

/// An address of the open web in an attribute, whole.
fn whole(base: &Url, raw: &str) -> Option<Url> {
    let raw = raw.trim();
    if raw.is_empty() || raw.starts_with('#') {
        return None;
    }
    let mut url = base.join(raw).ok()?;
    if url.scheme() == "http" {
        url.set_scheme("https").ok()?;
    }
    url.set_fragment(None);
    super::recipe::open_address(&url).then_some(url)
}

fn attr<'a>(e: ElementRef<'a>, name: &str) -> &'a str {
    e.value().attr(name).unwrap_or("").trim()
}

/// In the page's menu, header, footer or side column, not in what the page is about.
fn beside(e: ElementRef) -> bool {
    let mut top = false;
    let up = e.ancestors().filter_map(ElementRef::wrap);
    for a in std::iter::once(e).chain(up) {
        match (a.value().name(), attr(a, "role")) {
            ("nav" | "aside" | "select", _)
            | (_, "navigation" | "complementary" | "contentinfo" | "banner") => return true,
            // The header of an article holds its title.
            ("header" | "footer", _) => top = true,
            ("article" | "main", _) | (_, "main") => return false,
            ("body", _) => break,
            _ => {}
        }
        let is = |c: &str| {
            [
                "sidebar",
                "widget-area",
                "breadcrumb",
                "breadcrumbs",
                "pagination",
                "menu",
            ]
            .contains(&c)
        };
        if a.value().classes().any(is) || is(attr(a, "id")) {
            return true;
        }
    }
    top
}

/// The first thing in a result this selector finds and `take` can use.
fn first<'a, T>(
    row: ElementRef<'a>,
    s: &str,
    take: impl Fn(ElementRef<'a>) -> Option<T>,
) -> Option<T> {
    if s == SELF {
        return take(row);
    }
    let s = selector(s).ok()?;
    row.select(&s).find_map(take)
}

fn text_of(e: ElementRef) -> Option<String> {
    let t = words_in(e);
    // A cover's own words, where a link holds nothing else.
    let t = if t.is_empty() {
        attr(e, "title").to_string()
    } else {
        t
    };
    (t.chars().count() > 1).then_some(t)
}

fn picture(base: &Url, e: ElementRef) -> Option<String> {
    ["data-src", "data-lazy-src", "data-original", "src"]
        .iter()
        .find_map(|a| whole(base, attr(e, a)))
        .map(String::from)
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Row {
    title: String,
    link: String,
    thumb: String,
    by: String,
    note: String,
}

fn rows(doc: &Document, base: &Url, h: &Html) -> Vec<Row> {
    let Ok(list) = selector(&h.list) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    doc.select(&list)
        .filter(|e| !beside(*e))
        .filter_map(|e| {
            let part = |s: &str| {
                (!s.is_empty())
                    .then(|| first(e, s, text_of))
                    .flatten()
                    .unwrap_or_default()
            };
            let link = first(e, &h.link, |a| whole(base, attr(a, "href")))?;
            Some(Row {
                title: first(e, &h.title, text_of)?,
                link: link.into(),
                thumb: if h.thumb.is_empty() {
                    String::new()
                } else {
                    first(e, &h.thumb, |i| picture(base, i)).unwrap_or_default()
                },
                by: part(&h.by),
                note: part(&h.note),
            })
        })
        .filter(|r| seen.insert(r.link.clone()))
        .take(MAX_ROWS)
        .collect()
}

/// The results of a page.
pub fn read(html: &str, base: &Url, rule: &Html) -> Value {
    let doc = Document::parse_document(html);
    let entries: Vec<Value> = rows(&doc, base, rule)
        .into_iter()
        .map(|r| json!({"title": r.title, "link": r.link, "thumb": r.thumb, "by": r.by, "note": r.note}))
        .collect();
    json!({ "entries": entries })
}

/// The files a page leads to. Pictures only when there is nothing else: a cover isn't the book.
pub fn files(html: &str, base: &Url) -> Value {
    const ARCHIVE: [&str; 3] = ["zip", "rar", "7z"];
    let known = |name: &str| {
        pick::kind_of(name).is_some()
            || pick::ending(name).is_some_and(|e| ARCHIVE.contains(&e.as_str()))
    };
    let doc = Document::parse_document(html);
    let all = Selector::parse(
        "a[href], audio[src], video[src], source[src], embed[src], iframe[src], object[data]",
    )
    .expect("a selector");
    let mut seen = HashSet::new();
    let mut found: Vec<(String, String)> = Vec::new();
    for e in doc.select(&all) {
        let raw = ["href", "src", "data"]
            .iter()
            .map(|a| attr(e, a))
            .find(|a| !a.is_empty())
            .unwrap_or("");
        let Some(url) = whole(base, raw) else {
            continue;
        };
        let Some((name, url)) = file_at(&url, &known) else {
            continue;
        };
        if !beside(e) && seen.insert(url.clone()) {
            found.push((name, url));
        }
    }
    if found
        .iter()
        .any(|(n, _)| pick::kind_of(n) != Some("picture"))
    {
        found.retain(|(n, _)| pick::kind_of(n) != Some("picture"));
    }
    let files: Vec<Value> = found
        .into_iter()
        .take(MAX_FILES)
        .map(|(name, url)| json!({"name": name, "url": url}))
        .collect();
    json!({ "files": files })
}

/// The file a result's own address is, where a list leads straight to the files.
pub fn direct(url: &Url) -> Option<Value> {
    let last = pick::last_part(url.as_str())?;
    pick::kind_of(&last)?;
    let (name, url) = file_at(url, &|n: &str| n == last)?;
    Some(json!({"files": [{"name": name, "url": url}]}))
}

/// The file an address stands for: itself, or the one a reader or a script is given.
fn file_at(url: &Url, known: &dyn Fn(&str) -> bool) -> Option<(String, String)> {
    let path = url.path().to_ascii_lowercase();
    // Pages that pass a file on to another service, or a wiki's page about one.
    if ["/send/", "/share/", "/sharer/", "/intent/"]
        .iter()
        .any(|p| path.contains(p))
    {
        return None;
    }
    let last = pick::last_part(url.as_str()).unwrap_or_default();
    if known(&last) {
        let wiki = last
            .split_once(':')
            .is_some_and(|(space, _)| !space.is_empty() && space.chars().all(char::is_alphabetic));
        return (!wiki).then(|| (last, url.to_string()));
    }
    let (_, given) = url.query_pairs().find(|(_, v)| known(v))?;
    let name = given.rsplit('/').next()?.to_string();
    match url.join(&given) {
        Ok(file) if given.contains('/') => {
            let file = whole(url, file.as_str())?;
            Some((name, file.into()))
        }
        _ => Some((name, url.to_string())),
    }
}

/// The addresses of a page's own search, with `{query}` where the word goes; the likeliest first.
pub fn searches(html: &str, base: &Url) -> Vec<String> {
    let doc = Document::parse_document(html);
    let forms = Selector::parse("form").expect("a selector");
    let inputs = Selector::parse("input[name]").expect("a selector");
    let mut found: Vec<(u32, String)> = Vec::new();
    for f in doc.select(&forms) {
        if !matches!(attr(f, "method").to_ascii_lowercase().as_str(), "" | "get") {
            continue;
        }
        let mut word: Option<(u32, &str)> = None;
        let mut fixed = Vec::new();
        for i in f.select(&inputs) {
            let (name, value) = (attr(i, "name"), attr(i, "value"));
            match attr(i, "type").to_ascii_lowercase().as_str() {
                kind @ ("" | "text" | "search") => {
                    let points = if kind == "search" { 3 } else { 0 }
                        + if super::find::is_word(name) { 2 } else { 0 };
                    if word.is_none_or(|(p, _)| points > p) {
                        word = Some((points, name));
                    }
                }
                // Once-only values make an address that is no use tomorrow.
                "hidden" if !value.is_empty() && value.len() < 24 && !once(name) => {
                    fixed.push((name, value))
                }
                _ => {}
            }
        }
        let Some((points, name)) = word else { continue };
        let action = attr(f, "action");
        let Some(mut url) = whole(
            base,
            if action.is_empty() {
                base.as_str()
            } else {
                action
            },
        ) else {
            continue;
        };
        let says = format!("{} {} {}", attr(f, "class"), attr(f, "id"), url.path());
        let points = points
            + if attr(f, "role") == "search" { 4 } else { 0 }
            + if says.to_ascii_lowercase().contains("search") {
                1
            } else {
                0
            };
        if points == 0 {
            continue;
        }
        url.set_query(None);
        if !fixed.is_empty() {
            url.query_pairs_mut().extend_pairs(&fixed);
        }
        let name: String = url::form_urlencoded::byte_serialize(name.as_bytes()).collect();
        let joint = if url.query().is_some() { '&' } else { '?' };
        let template = format!("{url}{joint}{name}={{query}}");
        if !found.iter().any(|(_, t)| *t == template) {
            found.push((points, template));
        }
    }
    found.sort_by_key(|(points, _)| std::cmp::Reverse(*points));
    found.into_iter().map(|(_, t)| t).collect()
}

/// A field made for one visit.
fn once(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["token", "csrf", "nonce", "session", "auth"]
        .iter()
        .any(|w| name.contains(w))
}

/// Words the site itself uses for its works, to look for: those in several of its links, but not
/// in most of them.
pub fn words(html: &str) -> Vec<String> {
    let doc = Document::parse_document(html);
    let links = Selector::parse("a[href]").expect("a selector");
    let mut count: HashMap<String, (usize, usize)> = HashMap::new();
    let mut texts = HashSet::new();
    for (i, a) in doc.select(&links).take(3000).enumerate() {
        let text = words_in(a);
        if beside(a) || !texts.insert(text.clone()) {
            continue;
        }
        let own: HashSet<&str> = text
            .split(|c: char| !c.is_alphabetic())
            // Chinese and Japanese say in two letters what others say in six.
            .filter(|w| {
                let least = if w.starts_with(|c| c > '\u{2e80}') {
                    2
                } else {
                    4
                };
                (least..=15).contains(&w.chars().count())
            })
            .collect();
        for w in own {
            count.entry(w.to_lowercase()).or_insert((0, i)).0 += 1;
        }
    }
    let most = (texts.len() / 2).max(2);
    let mut all: Vec<_> = count.into_iter().filter(|(_, (n, _))| *n <= most).collect();
    all.sort_by_key(|(_, (n, place))| (std::cmp::Reverse(*n), *place));
    all.into_iter().map(|(w, _)| w).take(8).collect()
}

/// A class that says what something is, not which one of many or how it is just now.
fn steady(c: &str) -> bool {
    const NOW: [&str; 10] = [
        "active", "current", "first", "last", "odd", "even", "selected", "sticky", "hover", "open",
    ];
    let digits = c.split(|c: char| !c.is_ascii_digit()).map(str::len).max();
    c.len() <= 40
        && c.starts_with(|c: char| c.is_ascii_alphabetic())
        && c.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        && digits.unwrap_or(0) < 3
        && !NOW.contains(&c)
}

fn plain_tag(e: ElementRef) -> Option<String> {
    let n = e.value().name();
    n.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        .then(|| n.to_string())
}

/// What an element is called from outside: by its id, its classes or what it is in.
fn place(e: ElementRef, deep: usize) -> Option<String> {
    let tag = plain_tag(e)?;
    if tag == "body" {
        return Some(tag);
    }
    let id = attr(e, "id");
    if steady(id) && !id.bytes().any(|b| b.is_ascii_digit()) {
        return Some(format!("#{id}"));
    }
    let classes: Vec<&str> = e.value().classes().filter(|c| steady(c)).take(2).collect();
    if !classes.is_empty() {
        return Some(format!("{tag}.{}", classes.join(".")));
    }
    match e.parent().and_then(ElementRef::wrap) {
        Some(p) if deep > 0 => Some(format!("{} > {tag}", place(p, deep - 1)?)),
        _ => Some(tag),
    }
}

/// The lists a page may have: what stands beside others of its sort and holds a link.
fn lists(doc: &Document) -> Vec<String> {
    let links = Selector::parse("a[href]").expect("a selector");
    let mut holds = HashSet::new();
    let mut order = Vec::new();
    for a in doc.select(&links) {
        for e in std::iter::once(a).chain(a.ancestors().filter_map(ElementRef::wrap)) {
            if !holds.insert(e.id()) {
                break;
            }
            order.push(e);
        }
    }
    let mut count: HashMap<String, usize> = HashMap::new();
    for e in order {
        let (Some(tag), Some(parent)) = (plain_tag(e), e.parent().and_then(ElementRef::wrap))
        else {
            continue;
        };
        if matches!(tag.as_str(), "body" | "head" | "html") || beside(e) {
            continue;
        }
        let Some(at) = place(parent, 2) else { continue };
        let of = |c: &str| format!("{at} > {tag}{c}");
        *count.entry(of("")).or_default() += 1;
        for c in e.value().classes().filter(|c| steady(c)).take(6) {
            *count.entry(of(&format!(".{c}"))).or_default() += 1;
        }
    }
    let mut all: Vec<_> = count.into_iter().filter(|(_, n)| *n >= FEW).collect();
    all.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    all.into_iter().take(MAX_LISTS).map(|(s, _)| s).collect()
}

/// How something in a result can be named from the result.
fn names_in(row: ElementRef, e: ElementRef) -> Vec<String> {
    if e.id() == row.id() {
        return vec![SELF.into()];
    }
    let Some(tag) = plain_tag(e) else {
        return Vec::new();
    };
    let mut own = vec![tag.clone()];
    own.extend(
        e.value()
            .classes()
            .filter(|c| steady(c))
            .take(4)
            .map(|c| format!("{tag}.{c}")),
    );
    for a in ["itemprop", "property", "rel"] {
        let v = attr(e, a);
        if !v.is_empty() && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            own.push(format!("{tag}[{a}=\"{v}\"]"));
        }
    }
    let mut out = own;
    let nth = |e: ElementRef| {
        let before = e.prev_siblings().filter(|n| n.value().is_element());
        before.count() + 1
    };
    let parent = e.parent().and_then(ElementRef::wrap);
    if let Some(p) = parent.filter(|p| p.id() != row.id())
        && let Some(up) = plain_tag(p)
    {
        out.push(format!("{up} > {tag}"));
        for c in p.value().classes().filter(|c| steady(c)).take(2) {
            out.push(format!("{up}.{c} > {tag}"));
        }
        // Title and author in two cells that nothing else tells apart.
        out.push(format!("{up}{NTH}{}) > {tag}", nth(p)));
    }
    out.push(format!("{tag}{NTH}{})", nth(e)));
    out
}

fn is_heading(e: ElementRef) -> bool {
    matches!(e.value().name(), "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

/// Called a title by the page itself.
fn is_named(e: ElementRef) -> bool {
    let class = |c: &str| {
        let c = c.to_ascii_lowercase();
        c == "title" || c.ends_with("-title") || c.ends_with("_title") || c == "name"
    };
    matches!(attr(e, "itemprop"), "name" | "headline") || e.value().classes().any(class)
}

/// Called one of these by the page itself.
fn says(e: ElementRef, words: &[&str]) -> bool {
    let s = ["class", "itemprop", "property", "rel"].map(|a| attr(e, a));
    let s = s.join(" ").to_ascii_lowercase();
    words.iter().any(|w| s.contains(w))
}

const MAKER: [&str; 2] = ["author", "byline"];

/// The link an element is in or holds.
fn link_of<'a>(row: ElementRef<'a>, e: ElementRef<'a>) -> Option<ElementRef<'a>> {
    let up = std::iter::once(e).chain(e.ancestors().filter_map(ElementRef::wrap));
    let mut inside = false;
    for a in up {
        if a.value().name() == "a" && !attr(a, "href").is_empty() {
            return Some(a);
        }
        if a.id() == row.id() {
            inside = true;
            break;
        }
    }
    let links = Selector::parse("a[href]").ok()?;
    inside.then(|| e.select(&links).next()).flatten()
}

/// The selector that finds `wanted` in the most results, and how many it finds.
fn name_for(
    rows: &[ElementRef],
    wanted: &[Option<ElementRef>],
    ok: &dyn Fn(ElementRef) -> bool,
) -> Option<(String, usize)> {
    let mut names: Vec<String> = Vec::new();
    for (row, e) in rows.iter().zip(wanted) {
        for n in e.map(|e| names_in(*row, e)).unwrap_or_default() {
            if !names.contains(&n) {
                names.push(n);
            }
        }
    }
    let hits = |n: &str| {
        rows.iter()
            .zip(wanted)
            .filter(|(row, e)| {
                let got = first(**row, n, |x| ok(x).then_some(x.id()));
                got.is_some() && got == e.map(|e| e.id())
            })
            .count()
    };
    names
        .into_iter()
        .map(|n| (hits(&n), n))
        .max_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.len().cmp(&a.1.len())))
        .map(|(n, s)| (s, n))
}

/// Which part of the results is their title, and how sure that is.
fn title_in<'a>(
    base: &Url,
    rows: &[ElementRef<'a>],
) -> Option<(String, Vec<Option<ElementRef<'a>>>, f64)> {
    let all = Selector::parse("*").expect("a selector");
    let mut names: Vec<String> = Vec::new();
    for row in rows.iter().take(SHOWN) {
        let parts = std::iter::once(*row).chain(row.select(&all));
        for e in parts
            .filter(|e| e.value().name() == "a" || is_heading(*e) || is_named(*e))
            .take(30)
        {
            for n in names_in(*row, e) {
                if !names.contains(&n) {
                    names.push(n);
                }
            }
        }
    }
    let links = Selector::parse("a[href]").expect("a selector");
    let mut best: Option<(f64, String, Vec<Option<ElementRef>>)> = None;
    for n in names {
        let got: Vec<Option<ElementRef>> = rows
            .iter()
            .map(|r| first(*r, &n, |e| text_of(e).map(|_| e)))
            .collect();
        let texts: Vec<String> = got.iter().flatten().filter_map(|e| text_of(*e)).collect();
        let covers = texts.len() as f64 / rows.len() as f64;
        if covers < 0.7 {
            continue;
        }
        let unlike = texts.iter().collect::<HashSet<_>>().len() as f64 / texts.len() as f64;
        let long = texts
            .iter()
            .map(|t| t.chars().count().min(40))
            .sum::<usize>() as f64
            / texts.len() as f64;
        let (mut kind, mut near) = (0.0, 0.0);
        for (row, e) in rows.iter().zip(&got) {
            let Some(e) = e else { continue };
            // Many works are called "Poetry", but each has a poet: who made it is no title.
            // The list may be of the makers' names alone.
            let up = e.ancestors().filter_map(ElementRef::wrap);
            let made = std::iter::once(*e)
                .chain(up)
                .take(3)
                .any(|a| says(a, &MAKER));
            kind += if made { 0.5 } else { 1.0 }
                * match () {
                    _ if is_heading(*e) => 3.0,
                    _ if is_named(*e) => 2.8,
                    _ if e
                        .ancestors()
                        .take(3)
                        .filter_map(ElementRef::wrap)
                        .any(is_heading) =>
                    {
                        3.0
                    }
                    _ => 1.5,
                };
            // The cover leads where the title leads; the author's name leads elsewhere.
            let href = |a: ElementRef| whole(base, attr(a, "href"));
            let own = link_of(*row, *e).and_then(href);
            let same = row
                .select(&links)
                .filter(|a| own.is_some() && href(*a) == own);
            let before = row
                .select(&links)
                .filter(|a| text_of(*a).is_some())
                .take_while(|a| own.is_some() && href(*a) != own)
                .count();
            near += match (own.is_some(), same.count()) {
                (false, _) => 0.6,
                (_, n) if n > 1 => 1.5,
                _ => 1.1,
            } / (1.0 + 0.15 * before as f64);
        }
        let count = texts.len() as f64;
        let score = covers * unlike * (0.4 + long / 40.0) * (kind / count) * (near / count);
        // Of two names for one thing the shorter one.
        let better = best.as_ref().is_none_or(|(s, old, _)| {
            score > s + 1e-9 || ((score - s).abs() <= 1e-9 && n.len() < old.len())
        });
        if better {
            best = Some((score, n, got));
        }
    }
    best.map(|(score, n, got)| (n, got, score))
}

/// What the results of a list have, or nothing when it isn't one.
fn describe(doc: &Document, base: &Url, list: &str) -> Option<(Html, f64)> {
    let s = selector(list).ok()?;
    let rows: Vec<ElementRef> = doc
        .select(&s)
        .filter(|e| !beside(*e))
        .take(MAX_ROWS)
        .collect();
    if rows.len() < FEW {
        return None;
    }
    // What stands in the list but isn't a result, such as its pages, has no title of that sort.
    let shown = &rows[..rows.len().min(60)];
    let (title, titles, sure) = title_in(base, shown)?;
    let links: Vec<Option<ElementRef>> = shown
        .iter()
        .zip(&titles)
        .map(|(r, t)| t.and_then(|t| link_of(*r, t)))
        .collect();
    let any = Selector::parse("a[href]").ok()?;
    let links: Vec<Option<ElementRef>> = if links.iter().flatten().count() >= FEW {
        links
    } else {
        shown.iter().map(|r| r.select(&any).next()).collect()
    };
    let usable = |e: ElementRef| whole(base, attr(e, "href")).is_some();
    let (link, hits) = name_for(shown, &links, &usable)?;
    if hits < FEW || hits * 10 < titles.iter().flatten().count() * 7 {
        return None;
    }
    let part =
        |wanted: &dyn Fn(ElementRef) -> bool, tags: &str, ok: &dyn Fn(ElementRef) -> bool| {
            let s = Selector::parse(tags).ok()?;
            let got: Vec<Option<ElementRef>> = shown
                .iter()
                .map(|r| r.select(&s).find(|e| wanted(*e) && ok(*e)))
                .collect();
            let (name, hits) = name_for(shown, &got, ok)?;
            (hits * 2 >= shown.len()).then_some(name)
        };
    let worded = |e: ElementRef| text_of(e).is_some();
    let thumb = part(&|_| true, "img", &|e| picture(base, e).is_some());
    let by = part(&|e| says(e, &MAKER), "a, span, p, div", &worded);
    let note = part(
        &|e| {
            (e.value().name() == "p" || says(e, &["excerpt", "summary", "desc", "snippet"]))
                && words_in(e).chars().count() >= 40
        },
        "p, div, span",
        &worded,
    );
    let more = if thumb.is_some() { 1.15 } else { 1.0 } * if note.is_some() { 1.05 } else { 1.0 };
    // Title and author, each on a line of its own, are parts of one result and not two. A grid
    // has several results in a row as well, so it is only a doubt.
    let mut holders: Vec<_> = rows.iter().filter_map(|r| r.parent()).collect();
    for _ in 0..3 {
        let own = holders.iter().map(|p| p.id()).collect::<HashSet<_>>().len();
        // Each still in something of its own: one further out.
        if own * 10 <= rows.len() * 9 {
            break;
        }
        holders = holders.iter().filter_map(|p| p.parent()).collect();
    }
    let holders = holders.iter().map(|p| p.id()).collect::<HashSet<_>>().len();
    let parts = holders >= FEW && rows.len() * 10 >= holders * 16;
    let more = if parts { more * 0.6 } else { more };
    let rule = Html {
        list: list.into(),
        title,
        link,
        thumb: thumb.unwrap_or_default(),
        by: by.unwrap_or_default(),
        note: note.unwrap_or_default(),
        ..Html::default()
    };
    Some((rule, sure * more))
}

/// Of one site, whatever name comes before its own.
pub fn related(a: &Url, b: &Url) -> bool {
    let name = |u: &Url| {
        let h = u.host_str().unwrap_or_default().to_ascii_lowercase();
        h.strip_prefix("www.").map(str::to_string).unwrap_or(h)
    };
    let (a, b) = (name(a), name(b));
    let last = |h: &str| {
        h.rsplitn(3, '.')
            .take(2)
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    let under = |a: &str, b: &str| a.strip_suffix(b).is_some_and(|r| r.ends_with('.'));
    a == b
        || under(&a, &b)
        || under(&b, &a)
        // "co.uk" is no site.
        || (last(&a) == last(&b) && last(&a).get(1).is_some_and(|n| n.len() > 3))
}

/// One page of a search: its text, its address and the word that was looked for.
#[derive(Clone, Copy)]
pub struct Searched<'a> {
    pub html: &'a str,
    pub url: &'a Url,
    pub word: &'a str,
}

/// The results alone: not links to the same search in another order, nor to other sites.
fn works(doc: &Document, s: &Searched, rule: &Html) -> Vec<Row> {
    let mut all = rows(doc, s.url, rule);
    all.retain(|r| {
        let Ok(u) = Url::parse(&r.link) else {
            return false;
        };
        let again = !s.word.is_empty()
            && u.path() == s.url.path()
            && u.query_pairs().any(|(_, v)| v == s.word);
        related(&u, s.url) && !again
    });
    all
}

/// The lists that are there for both words and have other works in them, the likeliest first.
pub fn learn(a: Searched, b: Searched) -> Vec<Html> {
    let (da, db) = (
        Document::parse_document(a.html),
        Document::parse_document(b.html),
    );
    let mut found: Vec<(f64, Html, HashSet<String>)> = Vec::new();
    for (place, list) in lists(&da).into_iter().enumerate() {
        let Some((rule, sure)) = describe(&da, a.url, &list) else {
            continue;
        };
        let links = |d: &Document, s: &Searched| -> HashSet<String> {
            works(d, s, &rule).into_iter().map(|r| r.link).collect()
        };
        let (x, y) = (links(&da, &a), links(&db, &b));
        if x.len() < FEW || y.len() < FEW {
            continue;
        }
        let new = 1.0 - x.intersection(&y).count() as f64 / x.union(&y).count() as f64;
        if new < 0.5 {
            continue;
        }
        let many = (x.len() + y.len()).min(100) as f64;
        // Of lists that are the same otherwise the more repeated one, which is looked at first.
        found.push((new * many * sure - place as f64 * 1e-6, rule, x));
    }
    best(found)
}

/// Three at most, and none that only says the same works again.
fn best(mut found: Vec<(f64, Html, HashSet<String>)>) -> Vec<Html> {
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out: Vec<(Html, HashSet<String>)> = Vec::new();
    for (_, rule, links) in found {
        let known = |(_, old): &(Html, HashSet<String>)| {
            old.intersection(&links).count() * 2 > links.len().min(old.len())
        };
        if !out.iter().any(known) {
            out.push((rule, links));
        }
        if out.len() == 3 {
            break;
        }
    }
    out.into_iter().map(|(r, _)| r).collect()
}

fn same_page(a: &str, b: &Url) -> bool {
    let bare = |u: &Url| {
        let host = u.host_str().unwrap_or_default().trim_start_matches("www.");
        format!(
            "{host}{}?{}",
            u.path().trim_end_matches('/'),
            u.query().unwrap_or("")
        )
    };
    Url::parse(a).is_ok_and(|a| bare(&a) == bare(b))
}

/// The list that has the link somebody clicked as a title. `None`: the page as ADM gets it
/// doesn't have it.
pub fn taught(s: Searched, link: &Url) -> Option<Html> {
    let doc = Document::parse_document(s.html);
    let mut found = Vec::new();
    for list in lists(&doc) {
        let Some((mut rule, sure)) = describe(&doc, s.url, &list) else {
            continue;
        };
        let mut all = rows(&doc, s.url, &rule);
        if !all.iter().any(|r| same_page(&r.link, link)) {
            // The right results, but another of their links was taken for the title.
            let Some(other) = around(&doc, s.url, &list, link) else {
                continue;
            };
            rule.title = other.clone();
            rule.link = other;
            all = rows(&doc, s.url, &rule);
            if !all.iter().any(|r| same_page(&r.link, link)) {
                continue;
            }
        }
        if all.len() >= FEW {
            let links = all.into_iter().map(|r| r.link).collect::<HashSet<_>>();
            found.push((links.len().min(50) as f64 * sure, rule, links));
        }
    }
    best(found).into_iter().next()
}

/// What the clicked link is called in the results of this list.
fn around(doc: &Document, base: &Url, list: &str, link: &Url) -> Option<String> {
    let s = selector(list).ok()?;
    let links = Selector::parse("a[href]").ok()?;
    let all: Vec<ElementRef> = doc.select(&s).filter(|e| !beside(*e)).collect();
    let row = all.iter().find_map(|r| {
        r.select(&links)
            .find(|a| {
                whole(base, attr(*a, "href")).is_some_and(|u| same_page(u.as_str(), link))
                    && text_of(*a).is_some()
            })
            .map(|a| (*r, a))
    })?;
    names_in(row.0, row.1).into_iter().find(|n| {
        let own = first(row.0, n, |e| text_of(e).map(|_| e.id()));
        let many = all.iter().filter(|r| first(**r, n, text_of).is_some());
        own == Some(row.1.id()) && many.count() * 10 >= all.len() * 7
    })
}

/// The list a page is about, when there is nothing to compare it with.
pub fn biggest(s: Searched) -> Vec<Html> {
    let doc = Document::parse_document(s.html);
    let main = Selector::parse("main, [role=main]").expect("a selector");
    let main = doc.select(&main).next().map(|m| m.id());
    let mut found = Vec::new();
    for list in lists(&doc) {
        // With nothing to compare, what the page itself calls its middle.
        let inside = |e: ElementRef| e.ancestors().any(|a| Some(a.id()) == main);
        let at = selector(&list).ok().and_then(|s| doc.select(&s).next());
        if main.is_some() && !at.is_some_and(inside) {
            continue;
        }
        let Some((rule, sure)) = describe(&doc, s.url, &list) else {
            continue;
        };
        let links: HashSet<String> = works(&doc, &s, &rule).into_iter().map(|r| r.link).collect();
        if links.len() >= FEW {
            found.push((links.len().min(100) as f64 * sure, rule, links));
        }
    }
    best(found)
}

/// The address of the pages after the first, with `{query}` and `{page}`; empty when the page
/// doesn't show it.
pub fn next(s: Searched) -> String {
    let doc = Document::parse_document(s.html);
    let links = Selector::parse("a[href]").expect("a selector");
    let all: Vec<(String, Url)> = doc
        .select(&links)
        .filter_map(|a| Some((words_in(a), whole(s.url, attr(a, "href"))?)))
        .filter(|(_, u)| related(u, s.url))
        .collect();
    let second = all.iter().filter(|(t, _)| t == "2").chain(all.iter());
    second
        .filter_map(|(_, u)| page_template(u, s.word))
        .next()
        .unwrap_or_default()
}

/// `/page/2/?s=word` with its gaps. Only an address that names the word and the page is one.
fn page_template(url: &Url, word: &str) -> Option<String> {
    let decoded = |s: &str| {
        percent_encoding::percent_decode_str(&s.replace('+', " "))
            .decode_utf8_lossy()
            .into_owned()
    };
    let (mut words, mut pages) = (0, 0);
    let mut before = String::new();
    let path: Vec<String> = url
        .path_segments()?
        .map(|p| {
            let at_page = matches!(before.as_str(), "page" | "p" | "sayfa" | "seite" | "pagina");
            before = p.to_ascii_lowercase();
            if decoded(p) == word {
                words += 1;
                "{query}".into()
            } else if p == "2" && at_page {
                pages += 1;
                "{page}".into()
            } else {
                p.to_string()
            }
        })
        .collect();
    let query: Vec<String> = url
        .query()
        .unwrap_or("")
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            let name = k.to_ascii_lowercase();
            if decoded(v) == word {
                words += 1;
                format!("{k}={{query}}")
            } else if v == "2"
                && pages == 0
                && (name.contains("page") || matches!(name.as_str(), "p" | "pg" | "sayfa" | "s"))
            {
                pages += 1;
                format!("{k}={{page}}")
            } else {
                p.to_string()
            }
        })
        .collect();
    if words != 1 || pages != 1 || url.path().contains(['{', '}']) {
        return None;
    }
    let mut out = format!("https://{}/{}", url.host_str()?, path.join("/"));
    if !query.is_empty() {
        out.push('?');
        out.push_str(&query.join("&"));
    }
    Some(out)
}

#[cfg(test)]
#[path = "page_tests.rs"]
mod tests;
