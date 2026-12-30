//! Catalogs and feeds (OPDS, Atom, RSS) as the JSON a recipe reads, whatever words they use:
//! `{title, search, entries: [{title, by, note, date, rights, license, thumb, page, more, seconds,
//! files: [{name, url, size, seconds}]}], files}`. `more` is the address of a work's own page of
//! the catalog, and `files` at the top are those of all entries, for reading such a page.

use std::collections::HashSet;

use roxmltree::{Document, Node, ParsingOptions};
use serde_json::{Value, json};
use url::Url;

use super::{MAX_FILES, pick};

/// More entries than this in one feed aren't read, and a file with more parts isn't at all.
const MAX_ENTRIES: usize = 5000;
const MAX_NODES: u32 = 2_000_000;

/// How to search a site, from its OpenSearch description.
#[derive(Debug, PartialEq)]
pub struct Described {
    pub name: String,
    /// With the gaps of a recipe.
    pub url: String,
}

/// The text of a file in the encoding it says it has.
pub fn decode(body: &[u8]) -> String {
    let head = String::from_utf8_lossy(&body[..body.len().min(200)]).into_owned();
    let named = head
        .strip_prefix("<?xml")
        .and_then(|h| h.split("?>").next())
        .and_then(|h| h.split_once("encoding="))
        .and_then(|(_, e)| e.trim_start().get(1..)?.split(['"', '\'']).next())
        .and_then(|e| encoding_rs::Encoding::for_label(e.as_bytes()));
    named.unwrap_or(encoding_rs::UTF_8).decode(body).0.into()
}

/// Whether an answer is XML or HTML and not JSON.
pub fn is_markup(body: &[u8]) -> bool {
    let body = body.strip_prefix(b"\xef\xbb\xbf").unwrap_or(body);
    body.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'<')
}

fn parse(text: &str) -> Option<Document<'_>> {
    let options = ParsingOptions {
        nodes_limit: MAX_NODES,
        ..Default::default()
    };
    Document::parse_with_options(text, options).ok()
}

/// Feeds use this one name of HTML, which XML doesn't know.
fn readable(body: &[u8]) -> String {
    decode(body).trim().replace("&nbsp;", "&#160;")
}

fn children<'a, 'i: 'a>(n: Node<'a, 'i>, name: &'a str) -> impl Iterator<Item = Node<'a, 'i>> {
    n.children()
        .filter(move |c| c.is_element() && c.tag_name().name() == name)
}

/// All the text in a node, also when it holds markup.
fn words(n: Node) -> String {
    let all: Vec<&str> = n
        .descendants()
        .filter(Node::is_text)
        .filter_map(|t| t.text())
        .collect();
    all.join(" ").trim().to_string()
}

fn first(n: Node, names: &[&str]) -> String {
    names
        .iter()
        .flat_map(|name| children(n, name).map(words).collect::<Vec<_>>())
        .find(|t| !t.is_empty())
        .unwrap_or_default()
}

fn join(base: &Url, link: &str) -> String {
    let link = link.trim();
    if link.is_empty() || link.starts_with("data:") {
        return String::new();
    }
    base.join(link).map(String::from).unwrap_or_default()
}

/// The ending of a file with this media type.
fn ending(kind: &str) -> &'static str {
    match kind.split(';').next().unwrap_or("").trim() {
        "application/epub+zip" => "epub",
        "application/pdf" => "pdf",
        "application/x-mobipocket-ebook" => "mobi",
        "application/vnd.amazon.ebook" | "application/vnd.amazon.mobi8-ebook" => "azw3",
        "application/x-fictionbook+xml" | "application/fb2+xml" => "fb2",
        "application/x-cbz" | "application/vnd.comicbook+zip" => "cbz",
        "image/vnd.djvu" => "djvu",
        "application/zip" => "zip",
        "text/plain" => "txt",
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/mp4" | "audio/x-m4a" | "audio/m4a" => "m4a",
        "audio/ogg" => "ogg",
        "audio/opus" => "opus",
        "audio/flac" | "audio/x-flac" => "flac",
        "audio/wav" | "audio/x-wav" => "wav",
        "video/mp4" | "video/x-m4v" => "mp4",
        "video/webm" => "webm",
        "video/quicktime" => "mov",
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        _ => "",
    }
}

/// A page to look at or another catalog, not a file to keep.
fn is_page(kind: &str) -> bool {
    kind.contains("html") || kind.contains("atom+xml") || kind.contains("rss+xml")
}

fn file(base: &Url, title: &str, n: Node, address: &str, size: &str) -> Option<Value> {
    let url = join(base, n.attribute(address)?);
    let kind = n.attribute("type").unwrap_or("");
    if url.is_empty() || is_page(kind) || kind.contains("adobe.adept") {
        return None;
    }
    let known = |n: &String| pick::kind_of(n).is_some();
    let name = pick::last_part(&url).filter(known).unwrap_or_else(|| {
        let own = n.attribute("title").unwrap_or(title);
        match ending(kind) {
            "" => own.to_string(),
            e => format!("{own}.{e}"),
        }
    });
    Some(json!({
        "name": name,
        "url": url,
        "size": n.attribute(size).unwrap_or(""),
        "seconds": n.attribute("duration").unwrap_or(""),
    }))
}

/// One work, from an Atom entry or an RSS item.
fn entry(e: Node, base: &Url) -> Value {
    let title = first(e, &["title"]);
    let mut files = Vec::new();
    let (mut page, mut more, mut thumb, mut license) = Default::default();
    let keep = |slot: &mut String, link: String| {
        if slot.is_empty() {
            *slot = link;
        }
    };
    for l in children(e, "link").take(MAX_FILES) {
        let Some(href) = l.attribute("href") else {
            // RSS: the page's address is the link's text.
            keep(&mut page, join(base, &words(l)));
            continue;
        };
        let rel = l.attribute("rel").unwrap_or("alternate");
        let kind = l.attribute("type").unwrap_or("");
        let to = join(base, href);
        // Lending, buying, samples and files behind another step aren't files to keep.
        let free = matches!(
            rel,
            "http://opds-spec.org/acquisition" | "http://opds-spec.org/acquisition/open-access"
        ) && children(l, "indirectAcquisition").next().is_none();
        match rel {
            _ if free || rel == "enclosure" => {
                files.extend(file(base, &title, l, "href", "length"))
            }
            "alternate" | "related" if !ending(kind).is_empty() => {
                files.extend(file(base, &title, l, "href", "length"));
            }
            "subsection" | "alternate" if kind.contains("atom+xml") => keep(&mut more, to),
            "alternate" => keep(&mut page, to),
            "license" => license = to,
            r if r.ends_with("/thumbnail") => thumb = to,
            r if r.starts_with("http://opds-spec.org/image") => keep(&mut thumb, to),
            _ => {}
        }
    }
    for f in children(e, "enclosure").take(MAX_FILES) {
        files.extend(file(base, &title, f, "url", "length"));
    }
    let mut there: HashSet<String> = files
        .iter()
        .filter_map(|f: &Value| f["url"].as_str().map(str::to_string))
        .collect();
    // Media RSS puts a podcast's file here a second time.
    for m in e
        .descendants()
        .filter(|n| n.tag_name().name() == "content" && n.has_attribute("url"))
    {
        let kind = m.attribute("type").or(m.attribute("medium")).unwrap_or("");
        if kind.starts_with("image") && !files.is_empty() {
            keep(&mut thumb, join(base, m.attribute("url").unwrap_or("")));
        } else if let Some(f) = file(base, &title, m, "url", "fileSize")
            && files.len() < MAX_FILES
            && there.insert(f["url"].as_str().unwrap_or_default().to_string())
        {
            files.push(f);
        }
    }
    for n in e.descendants() {
        match n.tag_name().name() {
            "thumbnail" => keep(&mut thumb, join(base, n.attribute("url").unwrap_or(""))),
            "image" => keep(&mut thumb, join(base, n.attribute("href").unwrap_or(""))),
            _ => {}
        }
    }
    if page.is_empty() {
        page = Some(first(e, &["id", "guid"]))
            .filter(|i| i.starts_with("http"))
            .unwrap_or_default();
    }
    let makers: Vec<String> = children(e, "author")
        .map(|a| {
            Some(first(a, &["name"]))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| words(a))
        })
        .filter(|n| !n.is_empty())
        .take(5)
        .collect();
    let by = if makers.is_empty() {
        first(e, &["creator"])
    } else {
        makers.join(", ")
    };
    let note: String = first(e, &["summary", "content", "description"])
        .chars()
        .take(120)
        .collect();
    json!({
        "title": title,
        "by": by,
        "note": note,
        "date": first(e, &["issued", "published", "pubDate", "date"]),
        "rights": first(e, &["rights"]),
        "license": if license.is_empty() { first(e, &["license"]) } else { license },
        "thumb": thumb,
        "page": page,
        "more": if files.is_empty() { more } else { String::new() },
        "seconds": first(e, &["duration"]),
        "files": files,
    })
}

/// A catalog or feed; `base` is where it came from.
pub fn read(body: &[u8], base: &Url) -> Option<Value> {
    let text = readable(body);
    let doc = parse(&text)?;
    let root = doc.root_element();
    let (feed, items) = match root.tag_name().name() {
        "feed" => (root, "entry"),
        // OPDS: one work's page may be its entry alone.
        "entry" => (root, ""),
        "rss" => (children(root, "channel").next()?, "item"),
        "RDF" => (root, "item"),
        _ => return None,
    };
    let entries: Vec<Value> = if items.is_empty() {
        vec![entry(root, base)]
    } else {
        children(feed, items)
            .take(MAX_ENTRIES)
            .map(|e| entry(e, base))
            .collect()
    };
    let files: Vec<Value> = entries
        .iter()
        .filter_map(|e| e["files"].as_array())
        .flatten()
        .cloned()
        .collect();
    let search = children(feed, "link")
        .filter(|l| l.attribute("rel") == Some("search"))
        .find_map(|l| l.attribute("href"))
        .map(|h| gaps(base, h))
        .unwrap_or_default();
    Some(
        json!({ "title": first(feed, &["title"]), "search": search, "entries": entries, "files": files }),
    )
}

/// A search address of OpenSearch with a recipe's own gaps, whole.
fn gaps(base: &Url, template: &str) -> String {
    let mut out = String::new();
    let mut rest = template.trim();
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        let Some((gap, after)) = after.split_once('}') else {
            return String::new();
        };
        out.push_str(match gap.trim_end_matches('?') {
            "searchTerms" => "{query}",
            "count" => "{count}",
            "startPage" => "{page}",
            "startIndex" => "{start}",
            "language" => "*",
            "inputEncoding" | "outputEncoding" => "UTF-8",
            _ => "",
        });
        rest = after;
    }
    out.push_str(rest);
    // Joining writes the braces of a path as numbers.
    let whole = join(base, &out);
    // Asked over https like every address somebody pastes.
    let whole = match whole.strip_prefix("http://") {
        Some(rest) => format!("https://{rest}"),
        None => whole,
    };
    whole.replace("%7B", "{").replace("%7D", "}")
}

/// Reads an OpenSearch description: the way to search that a program can read the answer of.
pub fn open_search(body: &[u8], base: &Url) -> Option<Described> {
    let text = readable(body);
    let doc = parse(&text)?;
    let root = doc.root_element();
    if root.tag_name().name() != "OpenSearchDescription" {
        return None;
    }
    let ways: Vec<Node> = children(root, "Url")
        .filter(|u| matches!(u.attribute("rel"), None | Some("results")))
        .filter(|u| {
            !u.attribute("method")
                .is_some_and(|m| m.eq_ignore_ascii_case("post"))
        })
        .collect();
    let url = ["atom+xml", "rss+xml", "application/json"]
        .iter()
        .filter_map(|sort| {
            ways.iter()
                .find(|u| u.attribute("type").is_some_and(|t| t.contains(sort)))
        })
        .map(|u| gaps(base, u.attribute("template").unwrap_or("")))
        .find(|u| u.contains("{query}"))?;
    Some(Described {
        name: first(root, &["ShortName", "LongName"]),
        url,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(address: &str, xml: &str) -> Value {
        read(xml.as_bytes(), &Url::parse(address).unwrap()).unwrap()
    }

    #[test]
    fn a_paper_from_arxiv() {
        let f = at(
            "https://export.arxiv.org/api/query",
            r#"<?xml version='1.0' encoding='UTF-8'?>
            <feed xmlns:arxiv="http://arxiv.org/schemas/atom" xmlns="http://www.w3.org/2005/Atom"><title>arXiv</title>
              <entry><id>http://arxiv.org/abs/2103.02045v1</id><title>Origin of
                the Moon</title><published>2021-03-02T21:50:46Z</published>
                <link href="https://arxiv.org/abs/2103.02045v1" rel="alternate" type="text/html"/>
                <link href="https://arxiv.org/pdf/2103.02045v1" rel="related" type="application/pdf" title="pdf"/>
                <link rel="related" href="https://doi.org/10.1/x" title="doi"/>
                <author><name>A. One</name></author><author><name>B. Two</name></author></entry></feed>"#,
        );
        let e = &f["entries"][0];
        assert_eq!(e["by"], "A. One, B. Two");
        assert_eq!(e["page"], "https://arxiv.org/abs/2103.02045v1");
        assert_eq!(e["files"].as_array().unwrap().len(), 1);
        assert_eq!(e["files"][0]["url"], "https://arxiv.org/pdf/2103.02045v1");
        assert_eq!(e["files"][0]["name"], "pdf.pdf");
    }

    #[test]
    fn a_catalog_whose_books_have_pages_of_their_own() {
        let f = at(
            "https://www.gutenberg.org/ebooks/search.opds/?query=moon",
            r#"<feed xmlns="http://www.w3.org/2005/Atom"><title>Books: moon</title>
              <link rel="search" type="application/opensearchdescription+xml" href="/catalog/osd.xml"/>
              <entry><title>Frankenstein</title><content type="text">Mary Shelley</content>
                <link type="application/atom+xml;profile=opds-catalog" rel="subsection" href="/ebooks/84.opds"/>
                <link type="image/png" rel="http://opds-spec.org/image/thumbnail" href="data:image/png;base64,AAAA"/></entry></feed>"#,
        );
        assert_eq!(f["search"], "https://www.gutenberg.org/catalog/osd.xml");
        let e = &f["entries"][0];
        // A relative address belongs to the site the catalog came from.
        assert_eq!(e["more"], "https://www.gutenberg.org/ebooks/84.opds");
        assert_eq!(
            (&e["note"], &e["thumb"]),
            (&json!("Mary Shelley"), &json!(""))
        );
        let f = at(
            "https://www.gutenberg.org/ebooks/84.opds",
            r#"<feed xmlns="http://www.w3.org/2005/Atom"><title>F</title><entry><title>Frankenstein</title>
              <rights>Public domain in the USA.</rights>
              <link type="application/epub+zip" rel="http://opds-spec.org/acquisition" title="EPUB (no images)" length="294175" href="/ebooks/84.epub.noimages"/>
              <link type="image/jpeg" rel="http://opds-spec.org/image" href="/84.medium.jpg"/>
              <link type="image/jpeg" rel="http://opds-spec.org/image/thumbnail" href="/84.small.jpg"/></entry></feed>"#,
        );
        assert_eq!(f["files"][0]["name"], "EPUB (no images).epub");
        assert_eq!(f["files"][0]["size"], "294175");
        assert_eq!(
            f["entries"][0]["thumb"],
            "https://www.gutenberg.org/84.small.jpg"
        );
        assert_eq!(f["entries"][0]["more"], "");
    }

    #[test]
    fn what_is_lent_or_sold_is_no_file() {
        let link = |rel: &str, inner: &str| {
            format!(
                r#"<link rel="http://opds-spec.org/acquisition{rel}" type="application/epub+zip" href="/a.epub">{inner}</link>"#
            )
        };
        let count = |link: String| {
            let f = at(
                "https://a.org/",
                &format!(
                    r#"<feed xmlns="http://www.w3.org/2005/Atom" xmlns:opds="http://opds-spec.org/2010/catalog"><entry><title>A</title>{link}</entry></feed>"#
                ),
            );
            f["files"].as_array().unwrap().len()
        };
        assert_eq!(count(link("", "")), 1);
        assert_eq!(count(link("/open-access", "")), 1);
        for rel in ["/borrow", "/buy", "/sample", "/subscribe"] {
            assert_eq!(count(link(rel, "")), 0, "{rel}");
        }
        assert_eq!(
            count(link(
                "",
                r#"<opds:indirectAcquisition type="application/pdf"/>"#
            )),
            0
        );
    }

    #[test]
    fn a_podcast() {
        let f = at(
            "https://a.org/rss",
            r#"<?xml version="1.0"?><rss xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd" xmlns:media="http://search.yahoo.com/mrss/" version="2.0"><channel>
              <title><![CDATA[Count of Monte Cristo]]></title><link>https://a.org/</link>
              <item><title>Chapter&nbsp;1</title><link>https://a.org/1</link><pubDate>Tue, 01 May 2007 10:00:00 GMT</pubDate>
                <itunes:author>LibriVox</itunes:author><itunes:duration>21:05</itunes:duration><itunes:image href="https://a.org/1.jpg"/>
                <enclosure url="https://a.org/1.mp3" length="9000" type="audio/mpeg"/>
                <media:content url="https://a.org/1.mp3" type="audio/mpeg"/></item></channel></rss>"#,
        );
        assert_eq!(f["title"], "Count of Monte Cristo");
        let e = &f["entries"][0];
        assert_eq!(
            (&e["seconds"], &e["by"]),
            (&json!("21:05"), &json!("LibriVox"))
        );
        assert_eq!(
            (&e["page"], &e["thumb"]),
            (&json!("https://a.org/1"), &json!("https://a.org/1.jpg"))
        );
        assert_eq!(e["files"].as_array().unwrap().len(), 1);
        assert_eq!(e["files"][0]["name"], "1.mp3");
    }

    #[test]
    fn letters_of_an_old_encoding_stay() {
        // "Işığın" as ISO-8859-9.
        let mut body =
            br#"<?xml version="1.0" encoding="ISO-8859-9"?><rss><channel><title>"#.to_vec();
        body.extend([b'I', 0xfe, 0xfd, 0xf0, 0xfd, b'n']);
        body.extend(b"</title></channel></rss>");
        let f = read(&body, &Url::parse("https://a.org/").unwrap()).unwrap();
        assert_eq!(f["title"], "Işığın");
    }

    #[test]
    fn a_search_description() {
        let base = Url::parse("https://a.org/x/osd.xml").unwrap();
        let xml = |urls: &str| {
            format!(
                r#"<OpenSearchDescription xmlns="http://a9.com/-/spec/opensearch/1.1/"><ShortName>Books</ShortName>{urls}</OpenSearchDescription>"#
            )
        };
        let page = r#"<Url type="text/html" template="https://a.org/?q={searchTerms}"/>"#;
        let d = open_search(
            xml(&format!(r#"{page}<Url type="application/atom+xml;profile=opds-catalog" template="/find/{{searchTerms}}?n={{count?}}&amp;p={{startPage?}}&amp;a={{atom:author?}}"/>"#)).as_bytes(),
            &base,
        )
        .unwrap();
        assert_eq!(d.name, "Books");
        assert_eq!(d.url, "https://a.org/find/{query}?n={count}&p={page}&a=");
        let old = r#"<Url type="application/rss+xml" template="http://a.org/?q={searchTerms}"/>"#;
        let d = open_search(xml(old).as_bytes(), &base).unwrap();
        assert_eq!(d.url, "https://a.org/?q={query}");
        // A page for people is of no use here.
        assert_eq!(open_search(xml(page).as_bytes(), &base), None);
    }

    #[test]
    fn a_feed_without_end_is_cut_short() {
        let many: String = (0..30_000)
            .map(|i| format!(r#"<content url="/{i}.mp3" type="audio/mpeg"/>"#))
            .collect();
        let start = std::time::Instant::now();
        let f = at(
            "https://a.org/",
            &format!("<rss><channel><item><title>A</title>{many}</item></channel></rss>"),
        );
        assert_eq!(f["files"].as_array().unwrap().len(), MAX_FILES);
        let items = "<item/>".repeat(20_000);
        let f = at(
            "https://a.org/",
            &format!("<rss><channel>{items}</channel></rss>"),
        );
        assert_eq!(f["entries"].as_array().unwrap().len(), MAX_ENTRIES);
        assert!(start.elapsed().as_secs() < 10);
    }

    #[test]
    fn what_is_no_feed() {
        let base = Url::parse("https://a.org/").unwrap();
        for body in [
            "<!DOCTYPE html><html><body>x</body></html>",
            "<svg/>",
            "<feed>",
            "",
        ] {
            assert!(read(body.as_bytes(), &base).is_none(), "{body}");
        }
        assert!(is_markup(b"\xef\xbb\xbf\n <rss>") && !is_markup(b" {\"a\": 1}"));
    }
}
