//! "Freeze the page": a web page as one HTML file that opens without the internet, also when the
//! page is gone. The browser extension sends the page as it stands in the tab (scrolled, signed
//! in); without it the page is read from its address. The packing is done by monolith.

use anyhow::{Result, anyhow, bail};
use monolith::cache::Cache;
use monolith::cookies::Cookie;
use monolith::core::{MonolithOptions, create_monolithic_document_from_data, parse_media_type};
use monolith::html::parse_srcset;
use monolith::mhtml::is_mhtml;
use monolith::session::Session;
use regex::bytes::{Captures, Regex};

use super::{Core, sanitize_name};
use crate::events::CoreEvent;
use crate::model::{DownloadItem, ItemKind, MediaInfo, Status, now_ms};

/// The error of a page that is empty until its scripts ran, or closed to anything else: only a
/// browser can show it.
pub const NEEDS_BROWSER: &str = "page-needs-browser";
/// The error of an address that isn't a web page.
pub const NOT_A_PAGE: &str = "not-a-page";

/// Fewer letters than this with scripts around them: a page that draws itself in the browser.
const EMPTY_PAGE: usize = 200;
/// The HTML alone is never this large.
const MAX_HTML: u64 = 50 * 1024 * 1024;

#[derive(Default)]
pub struct PageRequest {
    pub url: String,
    pub title: Option<String>,
    /// The page as the browser has it: MHTML, or its HTML. `None`: read from the address.
    pub data: Option<Vec<u8>>,
    /// `a=1; b=2`, for the page's own site.
    pub cookies: String,
    pub user_agent: Option<String>,
}

/// The letters a reader sees, counted up to `EMPTY_PAGE`.
fn has_text(html: &str) -> bool {
    let mut letters = 0;
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        letters += rest[..open].chars().filter(|c| c.is_alphanumeric()).count();
        if letters >= EMPTY_PAGE {
            return true;
        }
        rest = &rest[open..];
        // What stands inside these isn't on the page.
        let hidden = ["script", "style", "noscript", "title", "template"]
            .into_iter()
            .find(|t| {
                rest.get(1..1 + t.len())
                    .is_some_and(|n| n.eq_ignore_ascii_case(t))
            });
        let end = match hidden {
            Some(t) => format!("</{t}"),
            None => ">".to_string(),
        };
        match rest.find(&end) {
            Some(i) => rest = &rest[i + end.len()..],
            None => return false,
        }
    }
    false
}

/// A picture is often there in ten sizes, and each would go into the file. This wide is enough
/// for a screen, so only one stays.
const PICTURE_WIDTH: f32 = 1400.0;

/// The address in a `srcset` whose picture comes closest to `PICTURE_WIDTH`.
fn best_size(srcset: &str) -> Option<&str> {
    let width = |d: &str| {
        let n: f32 = d.get(..d.len().saturating_sub(1))?.parse().ok()?;
        // "2x" of a width nobody told: about half a screen for each.
        Some(if d.ends_with('x') { n * 700.0 } else { n })
    };
    parse_srcset(srcset)
        .into_iter()
        .filter(|i| !i.path.is_empty())
        .min_by_key(|i| (width(i.descriptor.trim()).unwrap_or(700.0) - PICTURE_WIDTH).abs() as u32)
        .map(|i| i.path)
}

fn attribute<'a>(tag: &'a [u8], name: &str) -> Option<&'a str> {
    let re = Regex::new(&format!(r#"(?is)\s{name}\s*=\s*(?:"([^"]*)"|'([^']*)')"#)).ok()?;
    let c = re.captures(tag)?;
    std::str::from_utf8(c.get(1).or(c.get(2))?.as_bytes()).ok()
}

/// Leaves each picture of the page in one size, and puts those in that wait for a script to
/// show them once they are scrolled to.
fn one_size_each(html: &[u8]) -> Vec<u8> {
    let picture = Regex::new(r"(?is)<picture\b.*?</picture\s*>").expect("regex");
    let source = Regex::new(r"(?is)<source\b[^>]*>").expect("regex");
    let img = Regex::new(r"(?is)<img\b[^>]*>").expect("regex");
    let old = Regex::new(
        r#"(?is)\s(?:src|srcset|sizes|loading|data-src|data-srcset|data-lazy-src)\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+)"#,
    )
    .expect("regex");
    let one = |tag: &[u8], other: Option<&str>| -> Vec<u8> {
        let real = |s: &&str| !s.trim().is_empty() && !s.trim_start().starts_with("data:");
        let src = attribute(tag, "srcset")
            .or_else(|| attribute(tag, "data-srcset"))
            .and_then(best_size)
            .filter(real)
            .or_else(|| attribute(tag, "data-src").filter(real))
            .or_else(|| attribute(tag, "data-lazy-src").filter(real))
            .or_else(|| attribute(tag, "src").filter(real))
            .or(other);
        let Some(src) = src.filter(|s| !s.contains('"')) else {
            return tag.to_vec();
        };
        let rest = old.replace_all(tag, &b""[..]);
        [&rest[..4], b" src=\"", src.as_bytes(), b"\"", &rest[4..]].concat()
    };
    let html = picture.replace_all(html, |c: &Captures| {
        let all = &c[0];
        let other = source
            .find(all)
            .and_then(|s| {
                attribute(s.as_bytes(), "srcset").or_else(|| attribute(s.as_bytes(), "data-srcset"))
            })
            .and_then(best_size);
        let without = source.replace_all(all, &b""[..]).into_owned();
        img.replace_all(&without, |i: &Captures| one(&i[0], other))
            .into_owned()
    });
    img.replace_all(&html, |i: &Captures| one(&i[0], None))
        .into_owned()
}

/// The HTML at an address, and the encoding its server names.
async fn fetch(url: &str, user_agent: &str, cookies: &str) -> Result<(Vec<u8>, Option<String>)> {
    let client = reqwest::Client::builder()
        .user_agent(user_agent)
        .timeout(std::time::Duration::from_secs(30))
        .build()?;
    let mut req = client
        .get(url)
        .header("accept", "text/html,application/xhtml+xml,*/*;q=0.5");
    if !cookies.is_empty() {
        req = req.header("cookie", cookies);
    }
    let resp = req.send().await?;
    // A site that turns everything but a browser away.
    if matches!(resp.status().as_u16(), 401 | 403 | 429 | 503) {
        bail!(NEEDS_BROWSER);
    }
    let resp = resp.error_for_status()?;
    let kind = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("text/html")
        .to_string();
    if !kind.contains("html") || resp.content_length().is_some_and(|n| n > MAX_HTML) {
        bail!(NOT_A_PAGE);
    }
    let (_, charset, _) = parse_media_type(&kind);
    let html = resp.bytes().await?.to_vec();
    if !has_text(&String::from_utf8_lossy(&html)) {
        bail!(NEEDS_BROWSER);
    }
    Ok((html, charset.filter(|c| !c.is_empty())))
}

fn user_agent(req: &PageRequest) -> String {
    req.user_agent
        .clone()
        .filter(|u| u.is_ascii() && !u.chars().any(|c| c.is_ascii_control()))
        .unwrap_or_else(|| crate::DEFAULT_USER_AGENT.into())
}

/// The page and its title.
fn pack(req: &PageRequest, encoding: Option<String>) -> Result<(Vec<u8>, Option<String>)> {
    let url = url::Url::parse(&req.url)?;
    if !matches!(url.scheme(), "http" | "https") {
        bail!(NOT_A_PAGE);
    }
    let options = MonolithOptions {
        ignore_errors: true,
        // The copy shows what was on the page; it runs nothing and asks nobody.
        no_js: true,
        isolate: true,
        no_video: true,
        no_audio: true,
        // Pictures that a script would bring often stand in there too, for readers without one.
        unwrap_noscript: false,
        silent: true,
        threads: 8,
        timeout: 15,
        user_agent: Some(user_agent(req)),
        ..Default::default()
    };
    let host = url.host_str().unwrap_or_default().to_string();
    let cookies: Vec<Cookie> = req
        .cookies
        .split("; ")
        .filter_map(|c| c.split_once('='))
        .map(|(name, value)| Cookie {
            domain: host.clone(),
            include_subdomains: false,
            path: "/".into(),
            https_only: url.scheme() == "https",
            expires: 0,
            name: name.into(),
            value: value.into(),
        })
        .collect();
    let session = Session::new(
        Some(Cache::new(0, None)),
        (!cookies.is_empty()).then_some(cookies),
        options,
    );
    let data = req.data.as_deref().unwrap_or_default();
    // The browser's own copy has each picture once, as it was shown.
    let data = match is_mhtml(data) {
        true => data.to_vec(),
        false => one_size_each(data),
    };
    let (html, title) =
        create_monolithic_document_from_data(session, data, encoding, Some(url.to_string()))
            .map_err(|e| anyhow!("{e}"))?;
    Ok((html, title.filter(|t| !t.trim().is_empty())))
}

impl Core {
    /// Saves a web page as one HTML file; it joins the list as a finished download.
    pub async fn freeze_page(&self, mut req: PageRequest) -> Result<DownloadItem> {
        req.url = req.url.trim().to_string();
        let url = req.url.clone();
        let asked = req.title.take();
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            bail!(NOT_A_PAGE);
        }
        let mut encoding = Some("utf-8".to_string());
        if req.data.is_none() {
            let (html, named) = fetch(&url, &user_agent(&req), &req.cookies).await?;
            req.data = Some(html);
            encoding = named;
        }
        // monolith is blocking, and a page it can't take must not take ADM down.
        let (html, title) = tokio::task::spawn_blocking(move || pack(&req, encoding))
            .await
            .map_err(|_| anyhow!("the page could not be packed"))??;
        let title = title
            .or(asked)
            .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| {
                url::Url::parse(&url)
                    .ok()
                    .and_then(|u| u.host_str().map(str::to_string))
                    .unwrap_or_else(|| "page".into())
            });
        let short: String = title.chars().take(100).collect();
        let name = sanitize_name(&format!(
            "{}.html",
            prism_video::template::sanitize_component(short.trim())
        ));
        let dir = self.resolve_save_dir(&self.settings(), "documents");
        tokio::fs::create_dir_all(&dir).await?;
        let path = prism_video::media::unique_path(dir.join(name), |p| p.exists());
        tokio::fs::write(&path, &html).await?;
        let now = now_ms();
        let item = DownloadItem {
            id: uuid::Uuid::new_v4().simple().to_string(),
            // Like a file from another device: here already, nothing to download again.
            kind: ItemKind::Received,
            url: url.clone(),
            file_name: path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default(),
            save_dir: dir,
            size: Some(html.len() as u64),
            downloaded: html.len() as u64,
            status: Status::Completed,
            category: "documents".into(),
            added_at: now,
            last_try_at: Some(now),
            finished_at: Some(now),
            resumable: Some(false),
            connections: 1,
            position: self.next_position(None),
            media: Some(MediaInfo {
                title: Some(title),
                page_url: Some(url),
                ..Default::default()
            }),
            ..Default::default()
        };
        self.insert_items(vec![item.clone()])?;
        self.emit(CoreEvent::Completed(item.clone()));
        Ok(item)
    }

    /// `freeze` from the extension: answered at once, the page follows.
    pub(super) fn browser_freeze(&self, msg: &serde_json::Value) -> Result<(), &'static str> {
        use base64::Engine;
        let text = |k: &str| {
            msg.get(k)
                .and_then(serde_json::Value::as_str)
                .filter(|v| !v.is_empty())
                .map(str::to_string)
        };
        let url = text("pageUrl")
            .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
            .ok_or("missing pageUrl")?;
        let data = match (text("mhtml"), text("html")) {
            (Some(b64), _) => Some(
                base64::engine::general_purpose::STANDARD
                    .decode(b64)
                    .map_err(|_| "mhtml isn't base64")?,
            ),
            (None, html) => html.map(String::into_bytes),
        };
        let req = PageRequest {
            url,
            title: text("title"),
            data,
            cookies: text("cookies").unwrap_or_default(),
            user_agent: text("userAgent"),
        };
        let core = self.clone();
        let _rt = crate::rt::enter();
        tokio::spawn(async move {
            let name = req.title.clone().unwrap_or_else(|| req.url.clone());
            if let Err(e) = core.freeze_page(req).await {
                tracing::warn!("a page was not saved: {e:#}");
                core.emit(CoreEvent::Notify {
                    title: "The page could not be saved".into(),
                    body: name,
                });
            }
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_stays_in_one_size() {
        let out = |h: &str| String::from_utf8(one_size_each(h.as_bytes())).unwrap();
        assert_eq!(
            out(
                r#"<p>ş</p><img alt="a" src="s.jpg" srcset="s.jpg 320w, m.jpg 1200w, l.jpg 4000w" sizes="50vw">"#
            ),
            r#"<p>ş</p><img src="m.jpg" alt="a">"#
        );
        // The picture a script would show later.
        assert_eq!(
            out(r#"<img src="data:image/gif;base64,AA" data-src="real.jpg">"#),
            r#"<img src="real.jpg">"#
        );
        assert_eq!(
            out(
                r#"<picture><source type="image/webp" srcset="a.webp 1x, b.webp 2x"><img alt=x></picture>"#
            ),
            r#"<picture><img src="b.webp" alt=x></picture>"#
        );
        assert_eq!(
            out(r#"<img src="data:image/gif;base64,AA">"#),
            r#"<img src="data:image/gif;base64,AA">"#
        );
    }

    #[test]
    fn a_page_drawn_by_scripts_has_no_text() {
        let long = "word ".repeat(80);
        assert!(has_text(&format!(
            "<html><body><p>{long}</p></body></html>"
        )));
        assert!(!has_text(&format!(
            "<html><title>{long}</title><body><div id=root></div><script>{long}</script></body></html>"
        )));
        assert!(!has_text("<html><body>Loading…</body></html>"));
    }
}
