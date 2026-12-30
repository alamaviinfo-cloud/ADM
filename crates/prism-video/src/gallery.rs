//! Pictures: posts, albums, boards and profiles.
//!
//! * Instagram posts are read by yt-dlp, which lists a post's pictures without an account.
//! * The other sites (X, Pinterest, Flickr, ArtStation, Bluesky, ...) are read by gallery-dl, a
//!   separate program installed when it's first needed (see [`crate::pytools`]).
//!
//! Only the list comes from them; the files are downloaded by the core like any other file.

use std::path::Path;
use std::time::Duration;

use serde_json::Value;

use crate::error::{Result, VideoError};
use crate::model::{GalleryEntry, GalleryInfo, RequestContext, VideoOptions};
use crate::process;
use crate::pytools::PyEnv;
use crate::tools::Tool;

pub(crate) const ENV: PyEnv = PyEnv {
    tool: Tool::GalleryDl,
    dir: "gallery-dl",
    packages: &["gallery-dl", "requests[socks]"],
};

/// The most pictures read from one page (a profile can have thousands).
pub const MAX_ENTRIES: usize = 200;
const READ_TIME: Duration = Duration::from_secs(180);

/// Sites made of pictures: their pages go straight to the picture picker.
const PICTURE_SITES: &[&str] = &[
    "pin.it",
    "flickr.com",
    "artstation.com",
    "bsky.app",
    "tumblr.com",
    "deviantart.com",
    "pixiv.net",
    "behance.net",
    "weibo.com",
    "imgur.com",
];

fn host_and_path(url: &str) -> Option<(String, Vec<String>)> {
    let u = url::Url::parse(url).ok()?;
    if !matches!(u.scheme(), "http" | "https") {
        return None;
    }
    let host = u.host_str()?.to_ascii_lowercase();
    let host = host.trim_start_matches("www.").trim_start_matches("m.");
    let path = u
        .path_segments()?
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    Some((host.to_string(), path))
}

fn on_site(host: &str, site: &str) -> bool {
    host == site || host.ends_with(&format!(".{site}"))
}

/// Pinterest has an address per country: `pinterest.com`, `tr.pinterest.com`, `pinterest.co.uk`.
fn is_pinterest(host: &str) -> bool {
    host.split('.')
        .rev()
        .skip(1)
        .take(2)
        .any(|p| p == "pinterest")
}

/// A page that only has pictures to offer.
pub fn is_picture_page(url: &str) -> bool {
    let Some((host, path)) = host_and_path(url) else {
        return false;
    };
    if is_pinterest(&host) || PICTURE_SITES.iter().any(|s| on_site(&host, s)) {
        // A blog or a user can be the host itself (`staff.tumblr.com`).
        return !path.is_empty() || on_site(&host, "tumblr.com") && host != "tumblr.com";
    }
    let at = |i: usize| path.get(i).map(String::as_str).unwrap_or("");
    if on_site(&host, "instagram.com") {
        return match at(0) {
            "" | "reel" | "reels" | "tv" | "p" | "explore" | "accounts" | "direct" => false,
            // `/name/p/…` and `/name/reel/…` are posts.
            _ => !matches!(at(1), "p" | "reel" | "tv"),
        };
    }
    if on_site(&host, "x.com") || on_site(&host, "twitter.com") {
        return match at(0) {
            "" | "i" | "home" | "explore" | "search" | "notifications" | "messages"
            | "settings" => false,
            _ => at(1).is_empty() || at(1) == "media",
        };
    }
    if on_site(&host, "tiktok.com") {
        return at(1) == "photo";
    }
    if on_site(&host, "facebook.com") {
        return matches!(at(0), "photo" | "photo.php" | "media") || at(1) == "photos";
    }
    false
}

/// A page that may hold a video or pictures: the pictures are looked for when it has no video.
pub fn may_have_pictures(url: &str) -> bool {
    host_and_path(url).is_some_and(|(host, _)| {
        [
            "x.com",
            "twitter.com",
            "reddit.com",
            "facebook.com",
            "tiktok.com",
        ]
        .iter()
        .any(|s| on_site(&host, s))
    })
}

/// An Instagram post (`/p/…`), where pictures and videos can be mixed.
pub fn is_instagram_post(url: &str) -> bool {
    host_and_path(url).is_some_and(|(host, path)| {
        on_site(&host, "instagram.com") && path.iter().take(2).any(|p| p == "p")
    })
}

/// yt-dlp's answers for a post without a video in it.
pub fn has_no_video(err: &VideoError) -> bool {
    let VideoError::ToolFailed {
        tool: Tool::YtDlp,
        message,
        ..
    } = err
    else {
        return false;
    };
    let m = message.to_ascii_lowercase();
    ["no video", "no media", "unsupported url", "no formats"]
        .iter()
        .any(|s| m.contains(s))
}

pub(crate) fn args(url: &str, opts: &VideoOptions, cookies: Option<&Path>) -> Vec<String> {
    let mut a: Vec<String> = vec![
        "--config-ignore".into(),
        "--no-input".into(),
        "--resolve-json".into(),
        "--range".into(),
        format!("1-{MAX_ENTRIES}"),
    ];
    if let Some(f) = cookies {
        a.push("--cookies".into());
        a.push(f.to_string_lossy().into_owned());
    } else if let Some(b) = &opts.cookies_from_browser {
        a.push("--cookies-from-browser".into());
        a.push(b.clone());
    }
    if let Some(p) = &opts.proxy
        && let Some((host, _)) = host_and_path(url)
        && !crate::proxy_bypassed(&host, &opts.proxy_bypass)
    {
        a.push("--proxy".into());
        a.push(p.clone());
    }
    a.push("--".into());
    a.push(url.into());
    a
}

/// Lists the pictures of a page with gallery-dl.
pub(crate) async fn read(
    python: &Path,
    url: &str,
    ctx: &RequestContext,
    opts: &VideoOptions,
) -> Result<GalleryInfo> {
    let cookies = crate::probe::write_cookie_file(url, ctx)?;
    let mut all = ["-I", "-m", "gallery_dl"].map(String::from).to_vec();
    all.extend(args(url, opts, cookies.as_ref().map(|f| f.0.as_path())));
    let out = process::run_capture(Tool::GalleryDl, python, &all, READ_TIME).await?;
    let stderr = String::from_utf8_lossy(&out.stderr);
    let failed = |message: String| VideoError::ToolFailed {
        tool: Tool::GalleryDl,
        code: out.status.code(),
        message,
    };
    let json: Value = serde_json::from_slice(&out.stdout).map_err(|_| {
        let last = stderr.lines().rev().find(|l| !l.trim().is_empty());
        failed(last.unwrap_or("no answer").to_string())
    })?;
    let info = parse(&json, url);
    if info.entries.is_empty() {
        return Err(failed(problem(&json).unwrap_or_else(|| {
            "no pictures here for visitors; the site may want you to log in".into()
        })));
    }
    Ok(info)
}

/// The error gallery-dl reports in its list, worded so that a missing login is recognized.
fn problem(json: &Value) -> Option<String> {
    let e = json
        .as_array()?
        .iter()
        .find(|m| m.get(0).and_then(Value::as_i64) == Some(-1))?
        .get(1)?;
    let message = text(e.get("message")).unwrap_or_default();
    let kind = text(e.get("error")).unwrap_or_default();
    let login = matches!(
        kind.as_str(),
        "AuthRequired" | "AuthorizationError" | "LoginRequired"
    ) || message.contains("401 ")
        || message.contains("403 ");
    Some(if login {
        format!("this page wants you to log in ({message})")
    } else {
        message
    })
}

fn text(v: Option<&Value>) -> Option<String> {
    let s = v?.as_str()?.trim();
    (!s.is_empty()).then(|| s.to_string())
}

/// Whose picture it is: the sites name this field differently.
fn author(meta: &Value) -> Option<String> {
    const FIELDS: [&str; 9] = [
        "author",
        "user",
        "username",
        "artist",
        "owner",
        "pinner",
        "uploader",
        "blog_name",
        "blog",
    ];
    const NAMES: [&str; 6] = [
        "name",
        "username",
        "handle",
        "full_name",
        "nick",
        "screen_name",
    ];
    FIELDS.iter().find_map(|f| match meta.get(f) {
        Some(o @ Value::Object(_)) => NAMES.iter().find_map(|n| text(o.get(n))),
        v => text(v),
    })
}

fn title(meta: &Value) -> Option<String> {
    ["title", "content", "description", "caption", "text"]
        .iter()
        .find_map(|f| text(meta.get(f)))
        // Links at the end of a post's text say nothing in a name.
        .map(|t| {
            t.split_whitespace()
                .filter(|w| !w.starts_with("https://") && !w.starts_with("http://"))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|t| !t.is_empty())
}

/// A smaller version of the picture for the picker, where the site has one at a known address.
fn small(url: &str) -> String {
    if url.contains("pbs.twimg.com/media/") {
        return url.replace("name=orig", "name=small");
    }
    if url.contains("i.pinimg.com/originals/") {
        return url.replace("/originals/", "/236x/");
    }
    url.to_string()
}

fn number(v: Option<&Value>) -> Option<u32> {
    v?.as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n > 0)
}

/// gallery-dl's list: `[3, address, details]` per file.
pub(crate) fn parse(json: &Value, page: &str) -> GalleryInfo {
    let files: Vec<(&str, &Value)> = json
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m.get(0).and_then(Value::as_i64) == Some(3))
        .filter_map(|m| Some((m.get(1)?.as_str()?, m.get(2)?)))
        // `ytdl:` and the like name a page for another program, not a file.
        .filter(|(u, _)| u.starts_with("https://") || u.starts_with("http://"))
        .collect();
    let mut found = Vec::new();
    for (url, meta) in &files {
        let ext = text(meta.get("extension"))
            .map(|e| e.to_ascii_lowercase())
            .filter(|e| e.len() <= 5 && e.chars().all(|c| c.is_ascii_alphanumeric()))
            .unwrap_or_else(|| "jpg".into());
        let video = matches!(ext.as_str(), "mp4" | "webm" | "mov" | "m4v" | "mkv");
        found.push(Found {
            url: url.to_string(),
            thumbnail: (!video).then(|| small(url)),
            video,
            ext,
            title: title(meta),
            author: author(meta),
            width: number(meta.get("width")),
            height: number(meta.get("height")),
        });
    }
    info(found, page, files.len() >= MAX_ENTRIES)
}

struct Found {
    url: String,
    thumbnail: Option<String>,
    video: bool,
    ext: String,
    title: Option<String>,
    author: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
}

/// At most `max` letters, cut at a word.
fn shorten(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max).collect();
    match cut.rfind(' ') {
        Some(i) if i > max / 2 => cut[..i].to_string(),
        _ => cut,
    }
}

fn info(found: Vec<Found>, page: &str, more: bool) -> GalleryInfo {
    let first = |f: fn(&Found) -> &Option<String>| {
        let one = found.first().and_then(|x| f(x).clone())?;
        found
            .iter()
            .all(|x| f(x).as_ref() == Some(&one))
            .then_some(one)
    };
    let uploader = first(|x| &x.author);
    let title = first(|x| &x.title);
    let count = found.len();
    let width = count.to_string().len().max(2);
    let entries = found
        .into_iter()
        .enumerate()
        .map(|(i, f)| {
            let mut stem: Vec<String> = [&f.author, &f.title]
                .into_iter()
                .flatten()
                .map(|s| shorten(s, 60))
                .collect();
            if stem.is_empty() {
                stem.push(host_and_path(page).map_or("Picture".into(), |(h, _)| h));
            }
            if count > 1 {
                stem.push(format!("{:0width$}", i + 1));
            }
            GalleryEntry {
                file_name: format!("{}.{}", stem.join(" - "), f.ext),
                url: f.url,
                thumbnail: f.thumbnail,
                video: f.video,
                width: f.width,
                height: f.height,
            }
        })
        .collect();
    GalleryInfo {
        title,
        uploader,
        webpage_url: page.to_string(),
        entries,
        more,
    }
}

/// An Instagram post as yt-dlp lists it (`--ignore-no-formats-error`): an entry without formats
/// is a picture, whose own address is its thumbnail in full size. `None`: no picture in it.
pub(crate) fn parse_instagram(json: &Value, page: &str) -> Option<GalleryInfo> {
    let single = [json.clone()];
    let entries: &[Value] = match json.get("entries").and_then(Value::as_array) {
        Some(e) => e,
        None => &single,
    };
    let formats = |e: &Value| {
        e.get("formats")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    if entries.iter().all(|e| !formats(e).is_empty()) {
        return None;
    }
    let found: Vec<Found> = entries
        .iter()
        .filter_map(|e| {
            let picture = text(e.get("thumbnail"));
            // A clip among the pictures: its file with picture and sound in one.
            let clip = formats(e)
                .into_iter()
                .filter(|f| {
                    let has = |k: &str| f.get(k).and_then(Value::as_str) != Some("none");
                    has("vcodec")
                        && has("acodec")
                        && f.get("protocol").and_then(Value::as_str) == Some("https")
                })
                .max_by_key(|f| f.get("height").and_then(Value::as_u64).unwrap_or(0));
            let author = text(e.get("channel")).or_else(|| text(e.get("uploader")));
            let title = title(&serde_json::json!({ "content": e.get("description") }));
            match clip {
                Some(f) => Some(Found {
                    url: text(f.get("url"))?,
                    thumbnail: picture,
                    video: true,
                    ext: "mp4".into(),
                    title,
                    author,
                    width: number(f.get("width")),
                    height: number(f.get("height")),
                }),
                None => Some(Found {
                    url: picture.clone()?,
                    thumbnail: picture,
                    video: false,
                    ext: "jpg".into(),
                    title,
                    author,
                    width: None,
                    height: None,
                }),
            }
        })
        .collect();
    (!found.is_empty()).then(|| info(found, page, false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn picture_pages_are_told_from_video_pages() {
        for url in [
            "https://www.pinterest.com/pin/858146903966145189/",
            "https://tr.pinterest.com/nasa/moon/",
            "https://www.pinterest.co.uk/pin/1/",
            "https://pin.it/abc",
            "https://www.flickr.com/photos/nasahqphoto/",
            "https://staff.tumblr.com/",
            "https://x.com/NASA",
            "https://x.com/NASA/media",
            "https://www.instagram.com/nasa/",
            "https://www.instagram.com/stories/nasa/123/",
            "https://www.tiktok.com/@nasa/photo/123",
            "https://www.facebook.com/photo/?fbid=1",
        ] {
            assert!(is_picture_page(url), "{url}");
        }
        for url in [
            "https://x.com/NASA/status/1",
            "https://x.com/home",
            "https://x.com/i/status/1",
            "https://www.instagram.com/reel/abc/",
            "https://www.instagram.com/p/abc/",
            "https://www.instagram.com/nasa/p/abc/",
            "https://www.instagram.com/",
            "https://www.tiktok.com/@nasa/video/123",
            "https://www.facebook.com/watch/?v=1",
            "https://www.pinterest.com/",
            "https://www.tumblr.com/",
            "https://www.youtube.com/watch?v=1",
            "https://notpinterest.com/pin/1",
            "ftp://pinterest.com/pin/1",
        ] {
            assert!(!is_picture_page(url), "{url}");
        }
    }

    #[test]
    fn a_post_with_four_pictures_is_listed() {
        let post = |n: u32| {
            json!([3, format!("https://pbs.twimg.com/media/A{n}?format=jpg&name=orig"), {
                "extension": "jpg", "width": 2048, "height": 1536,
                "content": "Thank you Big Two Toyota https://t.co/x",
                "author": {"name": "perrypumas", "nick": "Perry"}, "num": n}])
        };
        let g = parse(
            &json!([[2, {}], post(1), post(2), post(3)]),
            "https://x.com/a/status/1",
        );
        assert_eq!(g.entries.len(), 3);
        assert_eq!(g.uploader.as_deref(), Some("perrypumas"));
        assert_eq!(g.title.as_deref(), Some("Thank you Big Two Toyota"));
        assert_eq!(
            g.entries[1].file_name,
            "perrypumas - Thank you Big Two Toyota - 02.jpg"
        );
        assert_eq!(
            g.entries[0].thumbnail.as_deref(),
            Some("https://pbs.twimg.com/media/A1?format=jpg&name=small")
        );
        assert!(g.entries[0].url.ends_with("name=orig"));
        assert!(!g.more);
    }

    #[test]
    fn addresses_for_other_programs_are_left_out() {
        let g = parse(
            &json!([[3, "ytdl:https://x.com/a", {"extension": "mp4"}], [3, "text:hi", {}],
                    [3, "https://a.b/c.png", {"extension": "png"}]]),
            "https://imgur.com/a/x",
        );
        assert_eq!(g.entries.len(), 1);
        assert_eq!(g.entries[0].file_name, "imgur.com.png");
    }

    #[test]
    fn a_missing_login_is_said() {
        let j = json!([[-1, {"error": "AuthRequired", "message": "authenticated cookies needed"}]]);
        assert!(problem(&j).unwrap().contains("log in"));
        let j = json!([[-1, {"error": "HttpError", "message": "'404 Not Found' for 'x'"}]]);
        assert!(!problem(&j).unwrap().contains("log in"));
    }

    #[test]
    fn an_instagram_album_gives_its_pictures_and_clips() {
        let picture = json!({"formats": [], "thumbnail": "https://i/full.jpg",
            "channel": "everydayastronaut", "description": "I love it"});
        let clip = json!({"formats": [
                {"vcodec": "avc1", "acodec": "none", "height": 1920, "protocol": "https", "url": "https://v/silent"},
                {"height": 1280, "width": 720, "protocol": "https", "url": "https://v/both"}],
            "thumbnail": "https://i/clip.jpg", "channel": "everydayastronaut", "description": "I love it"});
        let page = "https://www.instagram.com/p/x/";
        let g = parse_instagram(&json!({"entries": [picture, clip]}), page).unwrap();
        assert_eq!(g.entries[0].url, "https://i/full.jpg");
        assert_eq!(
            g.entries[0].file_name,
            "everydayastronaut - I love it - 01.jpg"
        );
        assert!(g.entries[1].video);
        assert_eq!(g.entries[1].url, "https://v/both");
        // Only videos: the video window's business.
        assert!(parse_instagram(&json!({"entries": [clip]}), page).is_none());
        assert!(parse_instagram(&clip, page).is_none());
        // A post of one picture has no list.
        assert_eq!(parse_instagram(&picture, page).unwrap().entries.len(), 1);
    }

    #[test]
    fn long_texts_are_cut_at_a_word() {
        assert_eq!(shorten("bir iki üç", 20), "bir iki üç");
        assert_eq!(shorten("bir iki üç dört", 12), "bir iki üç");
    }
}
