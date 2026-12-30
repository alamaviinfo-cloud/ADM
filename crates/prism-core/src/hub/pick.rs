//! Which of a work's many files most people want, and what a file is called.

use std::collections::BTreeMap;

use super::FoundFile;

const VIDEO: [&str; 10] = [
    "mp4", "m4v", "webm", "mkv", "mov", "mpeg", "mpg", "avi", "ogv", "wmv",
];
const AUDIO: [&str; 7] = ["mp3", "m4a", "ogg", "opus", "flac", "wav", "aiff"];
const DOCUMENT: [&str; 10] = [
    "pdf", "epub", "docx", "txt", "zip", "azw3", "mobi", "fb2", "djvu", "cbz",
];
const PICTURE: [&str; 7] = ["jpg", "jpeg", "png", "webp", "tif", "tiff", "gif"];

pub fn ending(name: &str) -> Option<String> {
    let (stem, e) = name.rsplit_once('.')?;
    (!stem.is_empty() && (2..=5).contains(&e.len()) && e.bytes().all(|b| b.is_ascii_alphanumeric()))
        .then(|| e.to_ascii_lowercase())
}

/// The name at the end of an address or a path.
pub fn last_part(s: &str) -> Option<String> {
    let name = match url::Url::parse(s) {
        Ok(u) if u.has_host() => {
            let last = u.path_segments()?.next_back()?.to_string();
            percent_encoding::percent_decode_str(&last)
                .decode_utf8_lossy()
                .into_owned()
        }
        _ => s.rsplit('/').next()?.to_string(),
    };
    Some(name).filter(|n| !n.trim().is_empty())
}

fn known(e: &str) -> bool {
    e == "svg"
        || [&VIDEO[..], &AUDIO, &DOCUMENT, &PICTURE]
            .iter()
            .any(|l| l.contains(&e))
}

/// Which of the hub's kinds a file is, by its ending.
pub fn kind_of(name: &str) -> Option<&'static str> {
    if super::apps::system::only_program(name) {
        return Some(super::apps::KIND);
    }
    let e = ending(name)?;
    let is = |l: &[&str]| l.contains(&e.as_str());
    match () {
        _ if is(&VIDEO) => Some("video"),
        _ if is(&AUDIO) => Some("audio"),
        _ if is(&DOCUMENT) => Some("document"),
        _ if is(&PICTURE) || e == "svg" => Some("picture"),
        _ => None,
    }
}

/// A title that is a file's name, without its ending ("Moon.jpg").
pub fn without_ending(title: &str) -> &str {
    match ending(title).filter(|e| known(e)) {
        Some(e) => title[..title.len() - e.len() - 1].trim_end(),
        None => title,
    }
}

/// A title for a name: "AC/DC" is no path.
pub fn no_path(title: &str) -> String {
    title.replace(['/', '\\'], "-")
}

/// A work's title as a file name, with the ending of its address or `sort`. Empty: the server
/// names it.
pub fn name_for(title: &str, url: &str, sort: &str) -> String {
    let sort = match sort.trim().to_ascii_lowercase().as_str() {
        // Jamendo's words for its two sizes of MP3.
        "mp31" | "mp32" => "mp3".to_string(),
        s => s.to_string(),
    };
    let Some(e) = last_part(url)
        .and_then(|n| ending(&n))
        .filter(|e| known(e))
        .or_else(|| known(&sort).then_some(sort))
    else {
        return String::new();
    };
    // "Rain.wav" that comes as an MP3.
    let stem: String = no_path(without_ending(title)).chars().take(120).collect();
    format!("{}.{e}", stem.trim())
}

/// The name without its ending and without the marks of a smaller copy, to tell copies of one
/// thing from different things.
fn thing(name: &str) -> String {
    let mut s = name
        .rsplit_once('.')
        .map_or(name, |(s, _)| s)
        .to_lowercase();
    if let Some(i) = s.rfind('~') {
        s.truncate(i);
    }
    loop {
        let cut = [
            "_512kb", "_64kb", "_128kb", "_vbr", "_text", "_bw", ".ia", "_edit", "_hd", "_archive",
        ]
        .iter()
        .find_map(|m| s.strip_suffix(m).map(str::len));
        match cut {
            Some(n) if n > 0 => s.truncate(n),
            _ => return s,
        }
    }
}

/// Marks one file of the best sort for each thing: every track of an album, but one film.
pub fn mark_best(kind: &str, files: &mut [FoundFile]) {
    let order: &[&str] = match kind {
        "video" => &VIDEO,
        "audio" => &AUDIO,
        "picture" => &PICTURE,
        _ => &DOCUMENT,
    };
    // A film's copy with much fewer lines than its best one isn't what people want, however
    // well its sort plays.
    let lines = files.iter().filter_map(|f| f.height).max().unwrap_or(0);
    let small = |f: &FoundFile| kind == "video" && f.height.is_some_and(|h| h * 10 < lines * 7);
    let place = |f: &FoundFile| {
        ending(&f.name)
            .filter(|_| !small(f))
            .and_then(|e| order.iter().position(|o| *o == e))
    };
    // Pictures are chosen by size alone, the others by the sort that plays everywhere.
    let sort = match kind {
        "picture" => None,
        _ => match files.iter().filter_map(place).min() {
            Some(p) => Some(p),
            None => return,
        },
    };
    let mut things: BTreeMap<String, usize> = BTreeMap::new();
    for (i, f) in files.iter().enumerate() {
        if place(f).is_none() || sort.is_some_and(|s| place(f) != Some(s)) {
            continue;
        }
        things
            .entry(thing(&f.name))
            .and_modify(|b| {
                // Of the same size, or none told: the site puts the best first.
                if f.size.unwrap_or(0) > files[*b].size.unwrap_or(0) {
                    *b = i;
                }
            })
            .or_insert(i);
    }
    let mut best: Vec<usize> = things.into_values().collect();
    if kind != "audio" {
        // The thing handed in, not something made from it, and then the largest.
        best.sort_by_key(|&i| (!files[i].original, std::cmp::Reverse(files[i].size)));
        best.truncate(1);
    }
    for i in best {
        files[i].best = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn best(kind: &str, files: &[(&str, u64, bool)]) -> Vec<String> {
        let mut f: Vec<FoundFile> = files
            .iter()
            .map(|(n, s, o)| FoundFile {
                name: (*n).into(),
                size: (*s > 0).then_some(*s),
                original: *o,
                ..Default::default()
            })
            .collect();
        mark_best(kind, &mut f);
        f.into_iter().filter(|f| f.best).map(|f| f.name).collect()
    }

    #[test]
    fn a_film_is_one_file() {
        assert_eq!(
            best(
                "video",
                &[
                    ("a.gif", 9, false),
                    ("a.ogv", 60, false),
                    ("a.mp4", 400, true),
                    ("a_512kb.mp4", 70, false)
                ]
            ),
            ["a.mp4"]
        );
        assert_eq!(
            best(
                "video",
                &[
                    ("x~orig.mp4", 0, false),
                    ("x~large.mp4", 0, false),
                    ("x.srt", 0, false)
                ]
            ),
            ["x~orig.mp4"]
        );
    }

    #[test]
    fn a_small_copy_does_not_beat_the_film() {
        let mut f: Vec<FoundFile> = [("c_512kb.mp4", 240), ("c.mov", 480), ("c.ogv", 304)]
            .into_iter()
            .map(|(n, h)| FoundFile {
                name: n.into(),
                height: Some(h),
                ..Default::default()
            })
            .collect();
        mark_best("video", &mut f);
        assert_eq!(
            f.iter().map(|f| f.best).collect::<Vec<_>>(),
            [false, true, false]
        );
        // A little smaller, but it plays everywhere.
        f[0].height = Some(400);
        f.iter_mut().for_each(|f| f.best = false);
        mark_best("video", &mut f);
        assert_eq!(
            f.iter().map(|f| f.best).collect::<Vec<_>>(),
            [true, false, false]
        );
    }

    #[test]
    fn an_album_is_every_track_once() {
        assert_eq!(
            best(
                "audio",
                &[
                    ("1.flac", 90, true),
                    ("1.mp3", 20, false),
                    ("1_64kb.mp3", 5, false),
                    ("2.flac", 80, true),
                    ("2.mp3", 18, false),
                    ("cover.jpg", 3, true)
                ]
            ),
            ["1.mp3", "2.mp3"]
        );
    }

    #[test]
    fn a_book_is_its_pdf() {
        assert_eq!(
            best(
                "document",
                &[
                    ("b.epub", 5, false),
                    ("b.pdf", 50, true),
                    ("b_text.pdf", 30, false),
                    ("b_djvu.txt", 1, false)
                ]
            ),
            ["b.pdf"]
        );
        assert!(best("document", &[("b.jpg", 5, true)]).is_empty());
    }

    #[test]
    fn a_slash_in_a_title_does_not_cut_the_name() {
        assert_eq!(
            name_for("HTCPCP/1.0: a\\b", "https://a.org/rfc2324.txt", ""),
            "HTCPCP-1.0: a-b.txt"
        );
    }

    #[test]
    fn names_get_the_ending_of_the_file() {
        assert_eq!(
            name_for("Rain, Moderate, C.wav", "https://a.b/1/401275_hq.mp3", ""),
            "Rain, Moderate, C.mp3"
        );
        assert_eq!(
            name_for("Galata Kulesi", "https://a.b/x_b.jpg?utm=1", ""),
            "Galata Kulesi.jpg"
        );
        assert_eq!(name_for("Dr. No", "https://a.b/download/12", ""), "");
        assert_eq!(
            name_for("Dr. No", "https://a.b/?id=12", "mp32"),
            "Dr. No.mp3"
        );
        assert_eq!(name_for("Dr. No", "https://a.b/?id=12", "../x"), "");
        assert_eq!(without_ending("Moon.jpg"), "Moon");
    }
}
