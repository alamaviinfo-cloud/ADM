//! What an add-on answers, as Discover's own works and files. Sites are careless with their data
//! and so are their add-ons: what can be understood is taken, the rest is left out and logged.

use std::collections::HashSet;

use serde_json::{Value, json};
use url::Url;

use super::AddonInfo;
use crate::hub::recipe::{on_hosts, open_address};
use crate::hub::{
    Found, FoundFile, License, MAX_FILES, MAX_PAGE, address, checksum, number, pick, seconds, tidy,
    year,
};
use crate::manager::sanitize_name;

/// What the ids of add-ons start with among the sources of Discover.
pub(crate) const PREFIX: &str = "addon:";

const MAX_ID: usize = 500;
/// Lines about one answer; a careless list would fill the log otherwise.
pub(crate) const MAX_LINES: usize = 20;
/// Longer addresses are nobody's; they would only fill the window's memory.
const MAX_ADDRESS: usize = 4000;
/// Files that do something when they are opened, besides the programs `hub::apps` knows.
const RISKY: [&str; 48] = [
    // Windows
    "bat",
    "cmd",
    "com",
    "scr",
    "pif",
    "cpl",
    "ps1",
    "psm1",
    "vbs",
    "vbe",
    "js",
    "jse",
    "wsf",
    "wsh",
    "hta",
    "reg",
    "lnk",
    "url",
    "msp",
    "msc",
    "chm",
    "gadget",
    "application",
    "appx",
    "msix", // macOS
    "command",
    "tool",
    "terminal",
    "app",
    "action",
    "workflow",
    "scpt",
    "scptd",
    "applescript",
    "inetloc",
    "webloc",
    "fileloc",
    "mobileconfig",
    "prefpane",
    "kext", // Linux and the rest
    "sh",
    "run",
    "desktop",
    "apk",
    "jar",
    "jnlp",
    "xpi",
    "crx",
];

pub(crate) type Log<'a> = &'a mut dyn FnMut(String);

/// A value as text; sites write numbers as either.
pub(crate) fn text(v: &Value, name: &str) -> String {
    match v.get(name) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// The same for an address.
pub(crate) fn link(v: &Value, name: &str) -> String {
    let link = text(v, name);
    if link.len() > MAX_ADDRESS {
        return String::new();
    }
    link
}

/// What a work is read for: the add-on it is of and the kinds it may have. Works that say no kind
/// are of `kind`.
pub(crate) struct Reading<'a> {
    pub id: &'a str,
    pub hosts: &'a [String],
    pub kinds: &'a [&'a str],
    pub kind: Option<&'a str>,
}

/// One work, or what is wrong with it.
pub(crate) fn work(of: &Reading, v: &Value, log: Log) -> Result<Found, &'static str> {
    let id = text(v, "id");
    let title = tidy(&text(v, "title"));
    if title.is_empty() {
        return Err("no title");
    }
    if id.is_empty() {
        return Err("no id");
    }
    if id.chars().count() > MAX_ID {
        return Err("the id is longer than 500 letters");
    }
    let own = text(v, "kind");
    let own = of.kinds.iter().find(|k| **k == own).copied();
    let kind = own.or(of.kind).ok_or("no kind that is known")?;
    let own = match v.get("files") {
        None | Some(Value::Null) => Vec::new(),
        Some(f) => files(kind, f, log),
    };
    let license = link(v, "license");
    let mut found = Found {
        source: format!("{PREFIX}{}", of.id),
        id,
        kind: kind.into(),
        title,
        by: tidy(&text(v, "by")),
        year: year(&text(v, "year")),
        note: tidy(&text(v, "note")),
        license: License::read(&license, &license),
        thumb: link(v, "thumb"),
        page: address(&link(v, "page")),
        file: own.first().map(|f| f.url.clone()).unwrap_or_default(),
        own,
        ..Default::default()
    };
    if let [one] = &found.own[..] {
        found.size = one.size;
        found.seconds = one.seconds;
        found.height = one.height;
    }
    own_pictures(&mut found, of.hosts);
    Ok(found)
}

/// The works in the answer of `search`.
pub(crate) fn works(info: &AddonInfo, kind: &str, answer: &Value, log: Log) -> Vec<Found> {
    let mut lines = 0;
    let mut say = |text: String| {
        lines += 1;
        if lines <= MAX_LINES {
            log(text);
        }
    };
    let kinds: Vec<&str> = info.kinds.iter().map(String::as_str).collect();
    let of = Reading {
        id: &info.id,
        hosts: &info.hosts,
        kinds: &kinds,
        kind: Some(kind),
    };
    let mut seen = HashSet::new();
    let mut all = Vec::new();
    for (n, v) in list(answer, MAX_PAGE, "results", &mut say) {
        match work(&of, v, &mut |l| say(format!("result {n}, {l}"))) {
            Ok(w) if !seen.insert(w.id.clone()) => {
                say(format!("result {n}: its id was there before"));
            }
            Ok(w) => all.push(w),
            Err(wrong) => say(format!("result {n}: {wrong}")),
        }
    }
    all
}

/// The files in a work, or in the answer of `files`.
pub(crate) fn files(kind: &str, answer: &Value, log: Log) -> Vec<FoundFile> {
    let mut lines = 0;
    let mut say = |text: String| {
        lines += 1;
        if lines <= MAX_LINES {
            log(text);
        }
    };
    let mut all = Vec::new();
    for (n, v) in list(answer, MAX_FILES, "files", &mut say) {
        let url = link(v, "url");
        if url.is_empty() {
            say(format!("file {n}: no address"));
            continue;
        }
        let Some(url) = Url::parse(url.trim()).ok().filter(open_address) else {
            let url: String = url.chars().take(200).collect();
            say(format!("file {n}: not an open https address: {url}"));
            continue;
        };
        let url = String::from(url);
        let named = tidy(&text(v, "name"));
        if is_program(&named) || is_program(&url) {
            say(format!("file {n}: programs aren't offered"));
            continue;
        }
        all.push(FoundFile {
            name: Some(named)
                .filter(|n| !n.is_empty())
                .or_else(|| pick::last_part(&url))
                .unwrap_or_default(),
            url,
            size: number(&text(v, "size")),
            seconds: seconds(&text(v, "seconds")),
            height: number(&text(v, "height")),
            checksum: checksum(&text(v, "checksum")),
            ..Default::default()
        });
    }
    pick::mark_best(kind, &mut all);
    all.sort_by_key(|f| !f.best);
    // Of files whose names say nothing the first one is the work.
    if let Some(first) = all.first_mut() {
        first.best = true;
    }
    all
}

/// The entries of a list with their numbers, as people count.
fn list<'a>(
    answer: &'a Value,
    most: usize,
    what: &str,
    log: Log,
) -> impl Iterator<Item = (usize, &'a Value)> + use<'a> {
    let all = answer.as_array().map(Vec::as_slice).unwrap_or_default();
    if !answer.is_array() && !answer.is_null() {
        log("the answer is not a list".into());
    }
    if all.len() > most {
        log(format!("only the first {most} {what} are taken"));
    }
    all.iter().take(most).enumerate().map(|(i, v)| (i + 1, v))
}

/// Whether a file's name or address is a program's. What counts is the name it is saved with, and
/// of that the last ending alone: "a.tar.exe" is no archive.
pub(crate) fn is_program(name: &str) -> bool {
    let last = pick::last_part(name).unwrap_or_else(|| name.to_string());
    let last = sanitize_name(&last).to_ascii_lowercase();
    last.rsplit_once('.').is_some_and(|(_, e)| {
        pick::kind_of(&format!("x.{e}")) == Some("program") || RISKY.contains(&e)
    })
}

/// A picture's address could carry the words that were looked for to anywhere, so only the
/// add-on's own sites may show some.
pub(crate) fn own_pictures(found: &mut Found, hosts: &[String]) {
    if !own_picture(&found.thumb, hosts) {
        found.thumb.clear();
    }
}

pub(crate) fn own_picture(url: &str, hosts: &[String]) -> bool {
    Url::parse(url).is_ok_and(|u| on_hosts(hosts, &u))
}

/// A work as its add-on gave it, to ask for its files.
pub(crate) fn as_given(f: &Found) -> Value {
    json!({
        "id": f.id, "kind": f.kind, "title": f.title, "by": f.by, "year": f.year, "note": f.note,
        "page": f.page, "thumb": f.thumb,
        "license": f.license.as_ref().map(|l| l.name.clone()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn info() -> AddonInfo {
        serde_json::from_value::<super::super::manifest::Manifest>(
            serde_json::from_str(&crate::addons::tests::card("ornek", "1.0", &["ornek.org"]))
                .unwrap(),
        )
        .map(super::super::info_of)
        .unwrap()
    }

    fn read(answer: Value) -> (Vec<Found>, Vec<String>) {
        let mut log = Vec::new();
        let w = works(&info(), "document", &answer, &mut |l| log.push(l));
        (w, log)
    }

    fn read_files(answer: Value) -> (Vec<FoundFile>, Vec<String>) {
        let mut log = Vec::new();
        let f = files("document", &answer, &mut |l| log.push(l));
        (f, log)
    }

    #[test]
    fn sloppy_values_are_kept_and_tidied() {
        let (w, log) = read(json!([{
            "id": 7, "title": " Night &amp; <b>Day</b> ", "by": null, "year": 1968, "note": ["x"], "license": "CC0", "page": "https://ornek.org/7",
            "thumb": "https://img.ornek.org/7.jpg", "extra": 1,
            "files": [{"url": "https://dosya.org/a%20b.pdf", "size": "12345", "seconds": "1:01", "height": "720"}, null]
        }]));
        assert_eq!(log, ["result 1, file 2: no address"]);
        let f = &w[0];
        assert_eq!(
            (f.source.as_str(), f.id.as_str(), f.kind.as_str()),
            ("addon:ornek", "7", "document")
        );
        assert_eq!(
            (
                f.title.as_str(),
                f.by.as_str(),
                f.year.as_str(),
                f.note.as_str()
            ),
            ("Night & Day", "", "1968", "")
        );
        assert_eq!(
            (f.thumb.as_str(), f.page.as_str()),
            ("https://img.ornek.org/7.jpg", "https://ornek.org/7")
        );
        assert_eq!(f.license.as_ref().unwrap().name, "CC0");
        let own = &f.own[0];
        assert_eq!(
            (
                own.name.as_str(),
                own.size,
                own.seconds,
                own.height,
                own.best
            ),
            ("a b.pdf", Some(12345), Some(61), Some(720), true)
        );
        // With the letters of any language.
        assert_eq!(
            read(json!([{"id": "ئا", "title": "ئۇيغۇر خەلق ناخشىلىرى"}])).0[0].title,
            "ئۇيغۇر خەلق ناخشىلىرى"
        );
        // An object with the list in it, or no list at all.
        assert!(read(Value::Null).1.is_empty());
        assert_eq!(read(json!({"a": 1})).1, ["the answer is not a list"]);
    }

    #[test]
    fn a_work_without_id_or_title_is_left_out_and_logged() {
        let (w, log) = read(
            json!([{"id": "a", "title": "A"}, {"id": "b", "title": " "}, {"title": "C"}, "x", {"id": "x".repeat(501), "title": "D"}]),
        );
        assert_eq!(w.len(), 1);
        assert_eq!(
            log,
            [
                "result 2: no title",
                "result 3: no id",
                "result 4: no title",
                "result 5: the id is longer than 500 letters"
            ]
        );
    }

    #[test]
    fn the_same_id_twice_is_one_work() {
        let (w, log) = read(json!([{"id": "a", "title": "A"}, {"id": "a", "title": "B"}]));
        assert_eq!((w.len(), w[0].title.as_str(), log.len()), (1, "A", 1));
    }

    #[test]
    fn a_work_has_one_of_its_kinds() {
        let (w, _) = read(
            json!([{"id": 1, "title": "A", "kind": "audio"}, {"id": 2, "title": "B", "kind": "program"}]),
        );
        assert_eq!(
            w.iter().map(|f| f.kind.as_str()).collect::<Vec<_>>(),
            ["document", "document"]
        );
    }

    #[test]
    fn pictures_only_from_its_sites() {
        for thumb in [
            "https://takip.org/1.jpg",
            "http://ornek.org/1.jpg",
            "https://ornek.org.takip.org/1.jpg",
            "data:image/png;base64,AA",
        ] {
            assert_eq!(
                read(json!([{"id": 1, "title": "A", "thumb": thumb}])).0[0].thumb,
                "",
                "{thumb}"
            );
        }
    }

    #[test]
    fn programs_are_not_offered() {
        let (f, log) = read_files(json!([
            {"url": "https://a.org/kur.dmg"}, {"url": "https://a.org/1", "name": "a.exe"}, {"url": "https://a.org/x.apk", "name": "Kitap.pdf"},
            {"url": "https://a.org/x.command"}, {"url": "https://a.org/kitap.pdf"},
        ]));
        assert_eq!(
            f.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
            ["kitap.pdf"]
        );
        assert_eq!(log[0], "file 1: programs aren't offered");
        // The name is judged as it will be saved: without the dots and spaces at its end.
        for name in [
            "kur.pkg.",
            "kur.command.",
            "x.exe. ",
            "Kitap.tar.dmg",
            "x.tar.exe",
            "x.terminal",
            "a.tool",
            "a.workflow",
            "a.inetloc",
            "a.mobileconfig",
            "Kitap.pdf/x.PKG",
            "a.msi",
        ] {
            let (f, _) = read_files(json!([{"url": "https://a.org/d/1", "name": name}]));
            assert!(f.is_empty(), "{name}: {:?}", f[0].name);
        }
        let (f, _) = read_files(json!([{"url": "https://a.org/kur%2Epkg%2E"}]));
        assert!(f.is_empty());
        let (f, _) = read_files(
            json!([{"url": "https://a.org/a.tar.gz"}, {"url": "https://a.org/2", "name": "Kitap 1.0"}]),
        );
        assert_eq!(f.len(), 2);
    }

    #[test]
    fn endless_addresses_are_left_out() {
        let long = format!("https://ornek.org/{}", "a".repeat(5000));
        let (w, _) = read(json!([{"id": 1, "title": "A", "page": long, "thumb": long}]));
        assert_eq!((w[0].page.as_str(), w[0].thumb.as_str()), ("", ""));
        let (f, _) = read_files(json!([{"url": long}, {"url": "https://ornek.org/a.pdf"}]));
        assert_eq!(f.len(), 1);
    }

    #[test]
    fn no_more_than_the_limits() {
        let many = |n: usize| {
            json!(
                (0..n)
                    .map(|i| json!({"id": i, "title": "A", "url": "https://a.org/a.pdf"}))
                    .collect::<Vec<_>>()
            )
        };
        let (w, log) = read(many(201));
        assert_eq!(
            (w.len(), log),
            (
                200,
                vec!["only the first 200 results are taken".to_string()]
            )
        );
        let (f, log) = read_files(many(501));
        assert_eq!(
            (f.len(), log),
            (500, vec!["only the first 500 files are taken".to_string()])
        );
    }

    #[test]
    fn files_need_an_open_address() {
        let bad = [
            "http://a.org/a.pdf",
            "https://localhost/a.pdf",
            "https://10.0.0.1/a.pdf",
            "file:///etc/passwd",
            "a.pdf",
            "https://u:p@a.org/a.pdf",
        ];
        let (f, log) = read_files(json!(bad.map(|u| json!({"url": u}))));
        assert_eq!((f.len(), log.len()), (0, bad.len()));
        assert!(log[0].contains("http://a.org/a.pdf"), "{log:?}");
    }
}
