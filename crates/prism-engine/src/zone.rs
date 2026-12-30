//! Mark of the Web: tags a finished download as coming from the internet.
//!
//! Browsers write a `Zone.Identifier` alternate data stream next to every file they download, and
//! Windows reads it to decide whether SmartScreen checks the file, whether Office opens it in
//! Protected View and whether an archive tool passes the mark on to what it extracts. A file Prism
//! downloaded had no such stream, so a downloaded installer ran without any of those checks.
//!
//! The stream is written directly, the way Firefox does, instead of through
//! `IAttachmentExecute::Save`, which can block for a long time while it runs the antivirus scan.
//! See <https://firefox-source-docs.mozilla.org/toolkit/components/downloads/index.html>.
//!
//! macOS has the same thing as the extended attribute `com.apple.quarantine`: Gatekeeper checks a
//! program that has it before its first start, and leaves one without it alone.

use std::path::Path;

use url::Url;

/// The `Zone.Identifier` contents for a file downloaded from `host`, linked from `referrer`.
///
/// `ZoneId=3` is the Internet zone. User names and passwords are removed from both URLs, and a
/// URL that isn't http(s) or ftp(s) is left out, since it says nothing about where the file came
/// from (a `data:` URL can also be huge).
#[cfg_attr(not(windows), allow(dead_code))] // only the Windows build writes the stream
pub(crate) fn contents(host: &Url, referrer: Option<&str>) -> String {
    let mut out = String::from("[ZoneTransfer]\r\nZoneId=3\r\n");
    if let Some(r) = referrer
        .and_then(|r| Url::parse(r).ok())
        .and_then(|r| shareable(&r))
    {
        out.push_str("ReferrerUrl=");
        out.push_str(&r);
        out.push_str("\r\n");
    }
    if let Some(h) = shareable(host) {
        out.push_str("HostUrl=");
        out.push_str(&h);
        out.push_str("\r\n");
    }
    out
}

#[cfg_attr(not(windows), allow(dead_code))] // only the Windows build writes the stream
fn shareable(url: &Url) -> Option<String> {
    if !matches!(url.scheme(), "http" | "https" | "ftp" | "ftps") {
        return None;
    }
    let mut url = url.clone();
    let _ = url.set_username("");
    let _ = url.set_password(None);
    Some(url.to_string())
}

/// The value browsers write: "from the internet, not looked at yet", when, and by whom.
#[cfg(target_os = "macos")]
fn quarantine() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format!("0081;{now:08x};ADM;")
}

/// Writes the `Zone.Identifier` stream of `path`, or its quarantine on a Mac. Does nothing on
/// other systems.
///
/// A file on a drive without alternate data streams (FAT32, exFAT, many network shares) can't
/// carry the mark; that is logged and the download still counts as complete.
pub(crate) fn mark(path: &Path, host: &Url, referrer: Option<&str>) {
    #[cfg(windows)]
    {
        let mut stream = path.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        if let Err(e) = std::fs::write(&stream, contents(host, referrer)) {
            tracing::debug!("could not mark {} as downloaded: {e}", path.display());
        }
    }
    #[cfg(target_os = "macos")]
    if let Err(e) = xattr::set(path, "com.apple.quarantine", quarantine().as_bytes()) {
        tracing::debug!("could not mark {} as downloaded: {e}", path.display());
    }
    #[cfg(not(windows))]
    let _ = (path, host, referrer);
}

/// [`mark`] for a download the engine didn't fetch itself (a video, a stream, a torrent): every
/// file under `path`, which can be a torrent's folder. `source` is its address; one that isn't
/// http(s) or ftp(s), such as a magnet, leaves only the zone.
pub fn mark_all(path: &Path, source: &str, referrer: Option<&str>) {
    #[cfg(any(windows, target_os = "macos"))]
    {
        let Ok(host) = Url::parse(source) else {
            return;
        };
        let mut todo = vec![path.to_path_buf()];
        while let Some(p) = todo.pop() {
            match std::fs::symlink_metadata(&p) {
                Ok(m) if m.is_dir() => {
                    // On a Mac a program is a folder, and the folder has the mark.
                    #[cfg(target_os = "macos")]
                    mark(&p, &host, referrer);
                    if let Ok(entries) = std::fs::read_dir(&p) {
                        todo.extend(entries.flatten().map(|e| e.path()));
                    }
                }
                Ok(m) if m.is_file() => mark(&p, &host, referrer),
                _ => {}
            }
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = (path, source, referrer);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_and_referrer() {
        let host = Url::parse("https://cdn.example.com/files/setup.exe").unwrap();
        assert_eq!(
            contents(&host, Some("https://example.com/download")),
            "[ZoneTransfer]\r\nZoneId=3\r\n\
             ReferrerUrl=https://example.com/download\r\n\
             HostUrl=https://cdn.example.com/files/setup.exe\r\n"
        );
    }

    #[test]
    fn credentials_are_removed() {
        let host = Url::parse("ftp://user:secret@ftp.example.com/a.zip").unwrap();
        let text = contents(&host, Some("https://me:pw@example.com/"));
        assert!(!text.contains("secret") && !text.contains("user:") && !text.contains("pw@"));
        assert!(text.contains("HostUrl=ftp://ftp.example.com/a.zip\r\n"));
        assert!(text.contains("ReferrerUrl=https://example.com/\r\n"));
    }

    #[test]
    fn other_schemes_and_bad_referrers_are_left_out() {
        let host = Url::parse("data:text/plain,hello").unwrap();
        assert_eq!(
            contents(&host, Some("not a url")),
            "[ZoneTransfer]\r\nZoneId=3\r\n"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_mac_is_told_to_check_what_was_downloaded() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("Tool.app");
        let tool = app.join("Contents/MacOS/tool");
        std::fs::create_dir_all(tool.parent().unwrap()).unwrap();
        std::fs::write(&tool, b"x").unwrap();
        mark_all(&app, "https://example.com/tool.zip", None);
        for p in [&app, &tool] {
            let v = xattr::get(p, "com.apple.quarantine").unwrap().unwrap();
            let v = String::from_utf8(v).unwrap();
            assert!(v.starts_with("0081;") && v.ends_with(";ADM;"), "{v}");
        }
        assert_eq!(std::fs::read(&tool).unwrap(), b"x");
    }

    #[cfg(windows)]
    #[test]
    fn marks_every_file_of_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("Show").join("Season 1");
        std::fs::create_dir_all(&sub).unwrap();
        let files = [
            dir.path().join("Show").join("info.nfo"),
            sub.join("e01.mkv"),
        ];
        for f in &files {
            std::fs::write(f, b"x").unwrap();
        }
        mark_all(&dir.path().join("Show"), "magnet:?xt=urn:btih:00", None);
        for f in &files {
            let mut stream = f.as_os_str().to_owned();
            stream.push(":Zone.Identifier");
            assert_eq!(
                std::fs::read_to_string(&stream).unwrap(),
                "[ZoneTransfer]\r\nZoneId=3\r\n"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn writes_the_stream() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("setup.exe");
        std::fs::write(&file, b"MZ").unwrap();
        let host = Url::parse("https://example.com/setup.exe").unwrap();
        mark(&file, &host, None);
        let mut stream = file.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        let text = std::fs::read_to_string(&stream).unwrap();
        assert!(text.starts_with("[ZoneTransfer]\r\nZoneId=3\r\n"));
        assert!(text.contains("HostUrl=https://example.com/setup.exe"));
        // The file itself is untouched.
        assert_eq!(std::fs::read(&file).unwrap(), b"MZ");
    }
}
