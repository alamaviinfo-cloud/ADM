//! Kuaishou (快手) and Douyin (抖音): videos read from the page these sites show for a shared link.
//!
//! yt-dlp has no reader for Kuaishou, and its Douyin one only works with a browser's fresh
//! cookies. The page behind "share" opens for everybody, without an account, and has the
//! video's addresses in it. What is where in those pages comes from parse-video
//! (https://github.com/wujunwei928/parse-video, MIT, © wujunwei928).

use std::time::Duration;

use serde_json::{Value, json};
use url::Url;

use crate::error::{Result, VideoError};
use crate::model::{self, GalleryEntry, GalleryInfo, Probe, VideoOptions};

/// The share pages are made for phones.
const PHONE: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) \
    AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1";
const MAX_PAGE: usize = 8 << 20;
const PAGE_TIME: Duration = Duration::from_secs(40);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Address {
    Kuaishou(String),
    Douyin(String),
    /// A short link (`v.kuaishou.com/…`, `v.douyin.com/…`): it says where the video is.
    Short,
}

fn on(host: &str, sites: &[&str]) -> bool {
    sites
        .iter()
        .any(|s| host == *s || host.strip_suffix(s).is_some_and(|h| h.ends_with('.')))
}

const KUAISHOU: &[&str] = &["kuaishou.com", "chenzhongtech.com", "kuaishouapp.com"];
const DOUYIN: &[&str] = &["douyin.com", "iesdouyin.com"];

fn address(url: &str) -> Option<Address> {
    let u = Url::parse(url).ok()?;
    if !matches!(u.scheme(), "http" | "https") {
        return None;
    }
    let host = u.host_str()?.to_ascii_lowercase();
    let path: Vec<&str> = u.path_segments()?.filter(|s| !s.is_empty()).collect();
    let word = |s: &&str| {
        s.len() >= 5
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
    };
    if on(&host, KUAISHOU) {
        let id = match path[..] {
            ["short-video", id, ..] | ["fw", "photo" | "long-video", id, ..] => id,
            // A video on a user's page (`live.kuaishou.com/u/<user>/<video>`).
            ["u", _, id, ..] if host.starts_with("live.") => id,
            ["f", _] => return Some(Address::Short),
            [_] if host.starts_with("v.") => return Some(Address::Short),
            _ => return None,
        };
        return word(&id).then(|| Address::Kuaishou(id.into()));
    }
    if on(&host, DOUYIN) {
        let id = match path[..] {
            ["video" | "note", id, ..] | ["share", "video" | "note", id, ..] => id.to_string(),
            [_] if host.starts_with("v.") => return Some(Address::Short),
            // A video opened over a list (`/discover?modal_id=…`).
            _ => u.query_pairs().find(|(k, _)| k == "modal_id")?.1.into(),
        };
        return (id.len() >= 8 && id.bytes().all(|b| b.is_ascii_digit()))
            .then_some(Address::Douyin(id));
    }
    None
}

/// This module reads the address.
pub fn reads(url: &str) -> bool {
    address(url).is_some()
}

/// yt-dlp has a second way in (Douyin, with a browser's cookies).
pub(crate) fn ytdlp_may_read(url: &str) -> bool {
    Url::parse(url).is_ok_and(|u| u.host_str().is_some_and(|h| on(h, DOUYIN)))
}

pub(crate) async fn read(url: &str, opts: &VideoOptions) -> Result<Probe> {
    tokio::time::timeout(PAGE_TIME, read_now(url, opts))
        .await
        .map_err(|_| VideoError::Other("the site did not answer in time".into()))?
}

async fn read_now(url: &str, opts: &VideoOptions) -> Result<Probe> {
    let http = crate::tools::http_client(opts, false)?;
    let mut url = url.to_string();
    for _ in 0..5 {
        match address(&url) {
            Some(Address::Kuaishou(id)) => {
                let page = page(
                    &http,
                    &format!("https://v.m.chenzhongtech.com/fw/photo/{id}"),
                )
                .await?;
                return kuaishou(&page, &id);
            }
            Some(Address::Douyin(id)) => {
                let page = page(
                    &http,
                    &format!("https://www.iesdouyin.com/share/video/{id}/"),
                )
                .await?;
                let mut post = douyin(&page, &id)?;
                if let Post::Video { json, uri } = &mut post {
                    json["formats"] = douyin_formats(opts, json, uri).await?;
                }
                return post.into_probe();
            }
            Some(Address::Short) => {
                let res = http.get(&url).header("User-Agent", PHONE).send().await?;
                let next = res
                    .headers()
                    .get("location")
                    .and_then(|l| l.to_str().ok())
                    .and_then(|l| Url::parse(&url).ok()?.join(l).ok());
                match next {
                    Some(n) if address(n.as_str()).is_some() => url = n.into(),
                    _ => break,
                }
            }
            None => break,
        }
    }
    Err(VideoError::Unsupported(
        "this link does not lead to a single video".into(),
    ))
}

/// A page of the site itself; it may send on within the site only.
async fn page(http: &reqwest::Client, url: &str) -> Result<String> {
    let mut url = Url::parse(url).map_err(|e| VideoError::Other(e.to_string()))?;
    for _ in 0..5 {
        let mut res = http
            .get(url.clone())
            .header("User-Agent", PHONE)
            .send()
            .await?;
        if res.status().is_redirection() {
            let to = res
                .headers()
                .get("location")
                .and_then(|l| l.to_str().ok())
                .unwrap_or("");
            url = crate::tools::checked_redirect(url.as_str(), to)?;
            continue;
        }
        if !res.status().is_success() {
            return Err(VideoError::HttpStatus {
                status: res.status().as_u16(),
                url: url.into(),
            });
        }
        let mut body = Vec::new();
        while let Some(chunk) = res.chunk().await? {
            body.extend_from_slice(&chunk);
            if body.len() > MAX_PAGE {
                break;
            }
        }
        return Ok(String::from_utf8_lossy(&body).into_owned());
    }
    Err(VideoError::Other("too many redirects".into()))
}

/// The JSON a page's script puts in `window.<name>`.
fn state(page: &str, name: &str) -> Result<Value> {
    let missing =
        || VideoError::Other("the site shows this video only in a browser right now".into());
    let rest = &page[page.find(&format!("window.{name}")).ok_or_else(missing)?..];
    let rest = rest[rest.find('=').ok_or_else(missing)? + 1..].trim_start();
    // Only the first value: the script goes on after it.
    serde_json::Deserializer::from_str(rest)
        .into_iter::<Value>()
        .next()
        .and_then(|v| v.ok())
        .ok_or_else(missing)
}

fn gone() -> VideoError {
    VideoError::Other("this video was deleted or is not public".into())
}

fn text(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// `YYYYMMDD` in UTC, as yt-dlp gives it.
fn day(unix: i64) -> String {
    // Howard Hinnant's days-to-civil.
    let z = unix.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}{m:02}{d:02}")
}

fn probe_of(info: &Value) -> Result<Probe> {
    model::parse_probe_json(&info.to_string())
}

fn album(
    title: Option<String>,
    uploader: Option<String>,
    page: String,
    id: &str,
    urls: Vec<String>,
) -> Probe {
    let entries = urls
        .into_iter()
        .enumerate()
        .map(|(i, url)| {
            let ext = Url::parse(&url)
                .ok()
                .and_then(|u| {
                    u.path()
                        .rsplit_once('.')
                        .map(|(_, e)| e.to_ascii_lowercase())
                })
                .filter(|e| {
                    matches!(
                        e.as_str(),
                        "jpg" | "jpeg" | "png" | "webp" | "avif" | "heic"
                    )
                })
                .unwrap_or_else(|| "jpg".into());
            GalleryEntry {
                file_name: format!("{id}-{:02}.{ext}", i + 1),
                thumbnail: Some(url.clone()),
                url,
                ..Default::default()
            }
        })
        .collect();
    Probe::Gallery(GalleryInfo {
        title,
        uploader,
        webpage_url: page,
        entries,
        more: false,
    })
}

fn kuaishou(page: &str, id: &str) -> Result<Probe> {
    let state = state(page, "INIT_STATE")?;
    let answers = || state.as_object().into_iter().flat_map(|o| o.values());
    let Some(post) = answers().find(|v| v["photo"].is_object()) else {
        // 223: deleted; 226: still being checked by the site.
        return Err(gone());
    };
    if post["result"].as_i64().is_some_and(|r| r != 1) {
        return Err(gone());
    }
    let photo = &post["photo"];
    let title = text(&photo["caption"]);
    let uploader = text(&photo["userName"]);
    let web = format!("https://www.kuaishou.com/short-video/{id}");

    let atlas = &photo["ext_params"]["atlas"];
    if let (Some(cdn), Some(list)) = (atlas["cdn"][0].as_str(), atlas["list"].as_array())
        && !list.is_empty()
    {
        let urls = list
            .iter()
            .filter_map(|p| {
                Some(format!(
                    "https://{cdn}/{}",
                    p.as_str()?.trim_start_matches('/')
                ))
            })
            .collect();
        return Ok(album(title, uploader, web, id, urls));
    }

    let mut formats = Vec::new();
    let sets = photo["manifest"]["adaptationSet"].as_array();
    for r in sets
        .into_iter()
        .flatten()
        .flat_map(|s| s["representation"].as_array())
        .flatten()
    {
        let Some(url) = r["url"].as_str().filter(|u| u.starts_with("http")) else {
            continue;
        };
        let codec = match r["videoCodec"].as_str() {
            Some("hevc") => "hvc1",
            Some("av1") => "av01",
            _ => "avc1",
        };
        formats.push(json!({
            "format_id": format!("{}-{codec}-{}", r["qualityType"].as_str().unwrap_or("video"), formats.len()),
            "ext": "mp4",
            "vcodec": codec,
            "acodec": "mp4a.40.2",
            "width": r["width"], "height": r["height"], "fps": r["frameRate"],
            "tbr": r["avgBitrate"], "filesize": r["fileSize"],
            "url": url,
        }));
    }
    if formats.is_empty()
        && let Some(url) = photo["mainMvUrls"][0]["url"].as_str()
    {
        formats.push(json!({
            "format_id": "main", "ext": "mp4", "vcodec": "avc1", "acodec": "mp4a.40.2",
            "width": photo["width"], "height": photo["height"], "url": url,
        }));
    }
    if formats.is_empty() {
        return Err(gone());
    }
    probe_of(&json!({
        "id": id,
        "title": title.unwrap_or_else(|| format!("Kuaishou {id}")),
        "uploader": uploader,
        "uploader_id": text(&photo["kwaiId"]),
        "duration": photo["duration"].as_f64().map(|ms| ms / 1000.0),
        "upload_date": photo["timestamp"].as_i64().map(|ms| day(ms / 1000)),
        "thumbnail": photo["coverUrls"][0]["url"],
        "webpage_url": web,
        "extractor": "kuaishou",
        "extractor_key": "Kuaishou",
        "formats": formats,
    }))
}

enum Post {
    /// Without its formats: their sizes have to be asked for.
    Video {
        json: Value,
        uri: String,
    },
    Album(Box<Probe>),
}

impl Post {
    fn into_probe(self) -> Result<Probe> {
        match self {
            Post::Video { json, .. } => probe_of(&json),
            Post::Album(p) => Ok(*p),
        }
    }
}

fn douyin(page: &str, id: &str) -> Result<Post> {
    let state = state(page, "_ROUTER_DATA")?;
    let post = state["loaderData"]
        .as_object()
        .into_iter()
        .flat_map(|o| o.values())
        .find_map(|v| v["videoInfoRes"]["item_list"].get(0))
        .ok_or_else(gone)?;
    let title = text(&post["desc"]);
    let uploader = text(&post["author"]["nickname"]);
    let web = format!("https://www.douyin.com/video/{id}");

    let pictures: Vec<String> = post["images"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| {
            let urls: Vec<&str> = i["url_list"]
                .as_array()?
                .iter()
                .filter_map(|u| u.as_str())
                .collect();
            // The same picture in several kinds; webp only when there is nothing else.
            urls.iter()
                .find(|u| !u.contains(".webp"))
                .or(urls.first())
                .map(|u| u.to_string())
        })
        .collect();
    if !pictures.is_empty() {
        return Ok(Post::Album(Box::new(album(
            title, uploader, web, id, pictures,
        ))));
    }

    let video = &post["video"];
    let uri = text(&video["play_addr"]["uri"]).ok_or_else(gone)?;
    Ok(Post::Video {
        json: json!({
            "id": id,
            "title": title.unwrap_or_else(|| format!("Douyin {id}")),
            "uploader": uploader,
            "uploader_id": text(&post["author"]["unique_id"]),
            "duration": video["duration"].as_f64().map(|ms| ms / 1000.0),
            "upload_date": post["create_time"].as_i64().map(day),
            "thumbnail": video["cover"]["url_list"][0],
            "webpage_url": web,
            "extractor": "douyin",
            "extractor_key": "Douyin",
            "width": video["width"], "height": video["height"],
        }),
        uri,
    })
}

/// The qualities Douyin has of a video. It answers every quality asked for, with another one
/// when it doesn't have it: the size tells them apart.
async fn douyin_formats(opts: &VideoOptions, info: &Value, uri: &str) -> Result<Value> {
    let http = crate::tools::http_client(opts, true)?;
    let ask = async |ratio: &'static str| {
        let url = Url::parse_with_params(
            "https://aweme.snssdk.com/aweme/v1/play/",
            [("video_id", uri), ("ratio", ratio), ("line", "0")],
        )
        .ok()?;
        let res = http
            .get(url.clone())
            .header("User-Agent", PHONE)
            .header("Range", "bytes=0-0")
            .send()
            .await
            .ok()?;
        let size: u64 = res
            .headers()
            .get("content-range")?
            .to_str()
            .ok()?
            .rsplit('/')
            .next()?
            .parse()
            .ok()?;
        Some((ratio, url.to_string(), size))
    };
    let (a, b, c, d) = tokio::join!(ask("default"), ask("1080p"), ask("720p"), ask("540p"));
    let found: Vec<_> = [d, c, b, a].into_iter().flatten().collect();
    let formats = douyin_list(info, &found);
    if formats.is_empty() {
        Err(gone())
    } else {
        Ok(formats.into())
    }
}

/// `found`: (quality, address, size), smallest first, `default` (the file as it was uploaded)
/// last.
fn douyin_list(info: &Value, found: &[(&str, String, u64)]) -> Vec<Value> {
    let (w, h) = (
        info["width"].as_f64().unwrap_or(0.0),
        info["height"].as_f64().unwrap_or(0.0),
    );
    let short = w.min(h);
    let mut out: Vec<Value> = Vec::new();
    for (i, (ratio, url, size)) in found.iter().enumerate() {
        let side: f64 = ratio.trim_end_matches('p').parse().unwrap_or(short);
        let twice = found[..i].iter().any(|f| f.2 == *size);
        // No quality above the video's own.
        if twice || (short > 0.0 && side > short) {
            continue;
        }
        let scale = if short > 0.0 { side / short } else { 0.0 };
        let original = *ratio == "default";
        out.push(json!({
            "format_id": if original { "original" } else { ratio },
            "ext": "mp4",
            // The upload can be either; the site's own versions are H.264.
            "vcodec": if original { Value::Null } else { "avc1".into() },
            "acodec": "mp4a.40.2",
            "width": (w * scale).round(), "height": (h * scale).round(),
            "filesize": size,
            "tbr": info["duration"].as_f64().filter(|d| *d > 0.0).map(|d| *size as f64 * 8.0 / 1000.0 / d),
            "url": url,
            "http_headers": { "User-Agent": PHONE },
        }));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        let k = |s: &str| Some(Address::Kuaishou(s.into()));
        let d = |s: &str| Some(Address::Douyin(s.into()));
        for (url, want) in [
            (
                "https://www.kuaishou.com/short-video/3x244er5vsnscni?authorId=1",
                k("3x244er5vsnscni"),
            ),
            (
                "https://kph1tf76.m.chenzhongtech.com/fw/long-video/3xy2he7izvn4khq?cc=x",
                k("3xy2he7izvn4khq"),
            ),
            (
                "https://live.kuaishou.com/u/newscctv/3x244er5vsnscni",
                k("3x244er5vsnscni"),
            ),
            ("https://v.kuaishou.com/GKTpYm", Some(Address::Short)),
            ("https://www.kuaishou.com/f/X-8abcDE", Some(Address::Short)),
            ("https://www.kuaishou.com/", None),
            ("https://www.kuaishou.com/profile/3xk46q9cdnvgife", None),
            ("https://notkuaishou.com/short-video/3x244er5vsnscni", None),
            (
                "https://www.douyin.com/video/6961737553342991651",
                d("6961737553342991651"),
            ),
            (
                "https://www.douyin.com/discover?modal_id=6961737553342991651",
                d("6961737553342991651"),
            ),
            (
                "https://www.iesdouyin.com/share/video/6961737553342991651/?region=CN",
                d("6961737553342991651"),
            ),
            ("https://v.douyin.com/iRNBho6u/", Some(Address::Short)),
            ("https://www.douyin.com/user/MS4wLjABAAAA", None),
            ("ftp://v.douyin.com/iRNBho6u/", None),
        ] {
            assert_eq!(address(url), want, "{url}");
        }
    }

    #[test]
    fn days() {
        assert_eq!(day(0), "19700101");
        assert_eq!(day(1_620_905_839), "20210513");
        assert_eq!(day(1_709_164_800), "20240229");
    }

    #[test]
    fn a_kuaishou_video() {
        let page = r#"<script>window.INIT_STATE = {"a":{"result":1},"b":{"result":1,"photo":{
            "caption":"Merhaba 快手","userName":"news","timestamp":1788390000761,"duration":130199,
            "coverUrls":[{"url":"https://c/x.jpg"}],
            "mainMvUrls":[{"url":"https://m/x.mp4"}],
            "manifest":{"adaptationSet":[{"representation":[
              {"url":"https://v/720.mp4","qualityType":"720p","videoCodec":"avc","width":1280,"height":720,"avgBitrate":2190,"fileSize":35645167,"frameRate":25},
              {"url":"https://v/1080.mp4","qualityType":"1080p","videoCodec":"hevc","width":1920,"height":1080,"avgBitrate":1574,"fileSize":25618114,"frameRate":25}]}]}}}}</script>"#;
        let Probe::Video(v) = kuaishou(page, "3x244er5vsnscni").unwrap() else {
            panic!()
        };
        assert_eq!(
            (v.title.as_str(), v.uploader.as_deref()),
            ("Merhaba 快手", Some("news"))
        );
        assert_eq!(
            (v.duration, v.upload_date.as_deref()),
            (Some(130.199), Some("20260902"))
        );
        let heights: Vec<_> = v.choices.iter().filter_map(|c| c.height).collect();
        assert!(
            heights.contains(&1080) && heights.contains(&720),
            "{heights:?}"
        );
        assert!(v.formats.iter().all(|f| f.usable && !f.fragmented));
    }

    #[test]
    fn a_kuaishou_album_and_a_deleted_video() {
        let page = r#"window.INIT_STATE={"b":{"result":1,"photo":{"caption":"c","ext_params":{"atlas":{"cdn":["p.example"],"list":["/a/1.webp","/a/2.jpg"]}}}}};more()"#;
        let Probe::Gallery(g) = kuaishou(page, "3xabc").unwrap() else {
            panic!()
        };
        assert_eq!(g.entries[0].url, "https://p.example/a/1.webp");
        assert_eq!(g.entries[1].file_name, "3xabc-02.jpg");
        assert!(
            kuaishou(
                r#"window.INIT_STATE={"b":{"result":223,"error_msg":"x"}}"#,
                "3xabc"
            )
            .is_err()
        );
        assert!(kuaishou("<html>captcha</html>", "3xabc").is_err());
    }

    #[test]
    fn a_douyin_video() {
        let page = r#"window._ROUTER_DATA = {"loaderData":{"video_layout":null,"video_(id)/page":{"videoInfoRes":{"item_list":[
            {"desc":"d","author":{"nickname":"n"},"create_time":1620905839,"images":null,
             "video":{"play_addr":{"uri":"v03"},"width":1080,"height":1920,"duration":20000}}]}}}}</script>"#;
        let Post::Video { json, uri } = douyin(page, "6961737553342991651").unwrap() else {
            panic!()
        };
        assert_eq!(uri, "v03");
        let u = |s: &str| s.to_string();
        let list = douyin_list(
            &json,
            &[
                ("540p", u("a"), 5),
                ("720p", u("b"), 7),
                ("1080p", u("c"), 7),
                ("default", u("d"), 9),
            ],
        );
        let ids: Vec<_> = list
            .iter()
            .map(|f| f["format_id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["540p", "720p", "original"]);
        assert_eq!(
            (list[1]["width"].as_f64(), list[1]["height"].as_f64()),
            (Some(720.0), Some(1280.0))
        );

        let gone = r#"window._ROUTER_DATA={"loaderData":{"p":{"videoInfoRes":{"item_list":[],"filter_list":[{}]}}}}"#;
        assert!(douyin(gone, "1").is_err());
    }
}
