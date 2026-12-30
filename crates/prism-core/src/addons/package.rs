//! The file an add-on comes in: a ZIP with its card, and either its code or a recipe.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail, ensure};
use sha2::{Digest, Sha256};

use super::BAD;
use super::manifest::Manifest;
use crate::hub::recipe::Recipe;

pub const CARD: &str = "adm-addon.json";
pub const CODE: &str = "main.js";
pub const RECIPE: &str = "recipe.json";
pub const ICON: &str = "icon.png";

pub const MAX_PACKAGE: usize = 2 * 1024 * 1024;
const MAX_UNPACKED: usize = 8 * 1024 * 1024;
const MAX_FILES: usize = 100;
/// Entries of any sort, those that are left out too.
const MAX_ENTRIES: usize = 2000;
const MAX_ICON: usize = 256 * 1024;

/// What an add-on does its work with.
#[derive(Debug, Clone, PartialEq)]
pub enum Body {
    /// Its modules by path; [`CODE`] is always there.
    Code(BTreeMap<String, String>),
    Recipe(Box<Recipe>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Package {
    pub manifest: Manifest,
    pub body: Body,
    pub icon: Option<Vec<u8>>,
    pub sha256: String,
}

pub type Files = BTreeMap<String, Vec<u8>>;

pub fn read(bytes: &[u8]) -> Result<Package> {
    read_files(bytes)
        .and_then(|f| understand(&f))
        .map(|p| Package {
            sha256: hex::encode(Sha256::digest(bytes)),
            ..p
        })
        .map_err(named)
}

/// Every error here says that the package is wrong, unless it says more already.
fn named(e: anyhow::Error) -> anyhow::Error {
    let text = format!("{e:#}");
    if text.starts_with("addon-") {
        anyhow!(text)
    } else {
        anyhow!("{BAD}: {text}")
    }
}

/// Whether a file belongs to an add-on; the marks of Finder, a readme or a licence don't.
fn belongs(name: &str) -> bool {
    !name.starts_with("__MACOSX/")
        && !name.split('/').any(|p| p.starts_with('.'))
        && [".js", ".json", ".png"].iter().any(|e| name.ends_with(e))
}

fn read_files(bytes: &[u8]) -> Result<Files> {
    ensure!(bytes.len() <= MAX_PACKAGE, "larger than 2 MB");
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).context("not a ZIP file")?;
    ensure!(zip.len() <= MAX_ENTRIES, "too many files");
    let mut files = Files::new();
    let mut left = MAX_UNPACKED;
    for i in 0..zip.len() {
        let entry = zip.by_index(i)?;
        let name = entry.name()?.to_string();
        let whole = name.strip_suffix('/').unwrap_or(&name);
        ensure!(
            !whole.contains(['\\', ':', '\0'])
                && !whole
                    .split('/')
                    .any(|p| p.is_empty() || p == "." || p == ".."),
            "a file is called {name:?}"
        );
        ensure!(!entry.is_symlink(), "{name} is a link");
        if entry.is_dir() || !belongs(&name) {
            continue;
        }
        ensure!(files.len() < MAX_FILES, "more than {MAX_FILES} files");
        // What the entry says about its size isn't asked.
        let mut data = Vec::new();
        entry.take(left as u64 + 1).read_to_end(&mut data)?;
        ensure!(data.len() <= left, "larger than 8 MB unpacked");
        left -= data.len();
        files.insert(name, data);
    }
    Ok(out_of_folder(files))
}

/// GitHub and Finder pack the folder itself: what lies in it is the add-on.
fn out_of_folder(files: Files) -> Files {
    if files.contains_key(CARD) {
        return files;
    }
    let top = |n: &String| n.split_once('/').map(|(t, _)| format!("{t}/"));
    let Some(folder) = files.keys().next().and_then(top) else {
        return files;
    };
    if !files.keys().all(|n| n.starts_with(&folder)) {
        return files;
    }
    files
        .into_iter()
        .map(|(n, b)| (n[folder.len()..].to_string(), b))
        .collect()
}

fn understand(files: &Files) -> Result<Package> {
    let words = |name: &str| -> Result<Option<String>> {
        let Some(b) = files.get(name) else {
            return Ok(None);
        };
        let s = std::str::from_utf8(b).with_context(|| format!("{name} isn't UTF-8"))?;
        Ok(Some(s.trim_start_matches('\u{feff}').to_string()))
    };
    let card = words(CARD)?.with_context(|| format!("{CARD} is missing"))?;
    let manifest = Manifest::parse(&card)?;
    let body = match (files.contains_key(CODE), words(RECIPE)?) {
        (true, None) => {
            let mut modules = BTreeMap::new();
            for name in files.keys().filter(|n| n.ends_with(".js")) {
                modules.insert(name.clone(), words(name)?.unwrap_or_default());
            }
            Body::Code(modules)
        }
        (false, Some(text)) => Body::Recipe(Box::new(recipe(&manifest, &text)?)),
        _ => bail!("either {CODE} or {RECIPE}"),
    };
    let icon = files.get(ICON).cloned();
    if let Some(i) = &icon {
        ensure!(
            i.len() <= MAX_ICON && i.starts_with(b"\x89PNG\r\n\x1a\n"),
            "{ICON}: a PNG of 256 KB at most"
        );
    }
    Ok(Package {
        manifest,
        body,
        icon,
        sha256: String::new(),
    })
}

/// A recipe that is what the card says: the card is what people see before they install it.
fn recipe(card: &Manifest, text: &str) -> Result<Recipe> {
    ensure!(
        card.screens.is_empty() && card.settings.is_empty(),
        "screens and settings need {CODE}"
    );
    let r = Recipe::parse(text).with_context(|| RECIPE.to_string())?;
    let sorted = |l: &[String]| {
        let mut l = l.to_vec();
        l.sort();
        l
    };
    let kinds: Vec<String> = r.kinds().iter().map(|k| k.to_string()).collect();
    let said = card.source.as_ref().map_or(&[][..], |s| &s.kinds);
    for (name, same) in [
        ("id", r.id == card.id),
        ("name", r.name == card.name),
        ("home", r.home == card.home),
        ("hosts", sorted(&r.hosts) == sorted(&card.hosts)),
        ("kinds", sorted(&kinds) == sorted(said)),
    ] {
        ensure!(same, "{name} is not the same in {CARD} and {RECIPE}");
    }
    Ok(r)
}

/// The add-on in a folder, as it would be once packed.
pub fn read_folder(dir: &Path) -> Result<Package> {
    read(&pack(&folder_files(dir).map_err(named)?)?)
}

/// The files of a folder that belong to an add-on.
pub fn folder_files(dir: &Path) -> Result<Files> {
    let mut files = Files::new();
    walk(dir, |name, path, _| {
        files.insert(name, std::fs::read(path)?);
        Ok(())
    })?;
    Ok(files)
}

/// Something that is different once a file of the folder was changed, came or went.
pub fn folder_state(dir: &Path) -> Result<String> {
    let mut all = Vec::new();
    walk(dir, |name, _, meta| {
        all.push(format!("{name} {} {:?}", meta.len(), meta.modified()?));
        Ok(())
    })
    .map_err(named)?;
    all.sort();
    Ok(all.join("\n"))
}

fn walk(
    dir: &Path,
    mut each: impl FnMut(String, &Path, std::fs::Metadata) -> Result<()>,
) -> Result<()> {
    let mut left = MAX_UNPACKED as u64;
    let mut seen = 0;
    let mut open = vec![(dir.to_path_buf(), String::new())];
    while let Some((at, before)) = open.pop() {
        for entry in std::fs::read_dir(&at)? {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            seen += 1;
            ensure!(seen <= MAX_ENTRIES, "too many files");
            // Links are left out: they may lead anywhere.
            let sort = entry.file_type()?;
            let whole = format!("{before}{name}");
            if sort.is_dir() && name != "node_modules" && !name.starts_with('.') {
                open.push((entry.path(), format!("{whole}/")));
            } else if sort.is_file() && belongs(&whole) {
                let meta = entry.metadata()?;
                ensure!(meta.len() <= left, "larger than 8 MB");
                left -= meta.len();
                each(whole, &entry.path(), meta)?;
            }
        }
    }
    Ok(())
}

/// Packs files into a package that [`read`] accepts.
pub fn pack(files: &Files) -> Result<Vec<u8>> {
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        w.start_file(name.as_str(), zip::write::SimpleFileOptions::default())?;
        w.write_all(bytes)?;
    }
    let bytes = w.finish()?.into_inner();
    read(&bytes)?;
    Ok(bytes)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;

    pub const CARD_TEXT: &str = r#"{"id":"ornek","name":"Örnek","version":"1.0","api":1,"author":"Ayşe","home":"https://ornek.org",
      "license":"MIT","about":{"en":"Searches."},"hosts":["ornek.org"],"source":{"kinds":["document"]}}"#;
    const RECIPE_TEXT: &str = r#"{"id":"ornek","name":"Örnek","home":"https://ornek.org","hosts":["ornek.org"],
      "search":[{"kinds":{"document":""},"url":"https://ornek.org/?q={query}","list":"r","item":{"title":"{t}","file":"{u}"}}]}"#;
    const MAIN: &str = "export async function search() { return []; }";
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n and the rest";

    pub fn files(list: &[(&str, &[u8])]) -> Files {
        list.iter()
            .map(|(n, b)| (n.to_string(), b.to_vec()))
            .collect()
    }

    fn zip(list: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in list {
            w.start_file(*name, SimpleFileOptions::default()).unwrap();
            w.write_all(bytes).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    fn wrong(list: &[(&str, &[u8])]) -> String {
        let e = read(&zip(list)).unwrap_err().to_string();
        assert!(e.starts_with(BAD), "{e}");
        e
    }

    const OK: [(&str, &[u8]); 2] = [(CARD, CARD_TEXT.as_bytes()), (CODE, MAIN.as_bytes())];

    fn and<'a>(more: &[(&'a str, &'a [u8])]) -> Vec<(&'a str, &'a [u8])> {
        OK.iter().chain(more).copied().collect()
    }

    #[test]
    fn a_zip_made_in_finder_is_read() {
        let p = read(&zip(&[
            ("ornek/", b""),
            ("ornek/adm-addon.json", CARD_TEXT.as_bytes()),
            ("ornek/main.js", MAIN.as_bytes()),
            ("ornek/lib/oku.js", b"export const a = 1;"),
            ("ornek/README.md", b"# Hi"),
            ("ornek/.DS_Store", b"\0\0"),
            ("__MACOSX/ornek/._main.js", b"\0\0"),
        ]))
        .unwrap();
        let Body::Code(modules) = &p.body else {
            panic!()
        };
        assert_eq!(
            modules.keys().collect::<Vec<_>>(),
            ["lib/oku.js", "main.js"]
        );
        assert_eq!(p.sha256.len(), 64);
        assert_eq!(p.manifest.name, "Örnek");
    }

    #[test]
    fn nothing_is_written_outside() {
        for name in ["../a.js", "/a.js", "a\\..\\b.js", "a/../../b.js", "C:/a.js"] {
            wrong(&and(&[(name, b"1")]));
        }
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in OK {
            w.start_file(name, SimpleFileOptions::default()).unwrap();
            w.write_all(bytes).unwrap();
        }
        w.add_symlink("x.js", "/etc/hosts", SimpleFileOptions::default())
            .unwrap();
        let e = read(&w.finish().unwrap().into_inner())
            .unwrap_err()
            .to_string();
        assert!(e.starts_with(BAD), "{e}");
    }

    #[test]
    fn a_zip_that_grows_is_refused() {
        let big = vec![b' '; MAX_UNPACKED + 1];
        let bytes = zip(&and(&[("a.js", &big)]));
        assert!(bytes.len() < MAX_PACKAGE);
        assert!(read(&bytes).is_err());
        // Its own word for its size counts for nothing.
        let mut lying = bytes.clone();
        let size = (big.len() as u32).to_le_bytes();
        let mut lies = 0;
        for i in 0..lying.len() - 4 {
            if lying[i..i + 4] == size {
                lying[i..i + 4].copy_from_slice(&5u32.to_le_bytes());
                lies += 1;
            }
        }
        assert!(lies > 0);
        assert!(read(&lying).is_err());
        let names: Vec<String> = (0..MAX_FILES).map(|n| format!("m{n}.js")).collect();
        let many: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b"1"[..])).collect();
        wrong(&and(&many));
        assert!(
            read(&vec![0; MAX_PACKAGE + 1])
                .unwrap_err()
                .to_string()
                .starts_with(BAD)
        );
        assert!(read(b"no zip").unwrap_err().to_string().starts_with(BAD));
    }

    #[test]
    fn code_or_recipe_never_both() {
        wrong(&and(&[(RECIPE, RECIPE_TEXT.as_bytes())]));
        wrong(&OK[..1]);
        assert!(wrong(&OK[1..]).contains(CARD));
        let p = read(&zip(&[OK[0], (RECIPE, RECIPE_TEXT.as_bytes())])).unwrap();
        assert!(matches!(p.body, Body::Recipe(r) if r.id == "ornek"));
    }

    #[test]
    fn the_recipe_must_match_the_card() {
        for (from, to) in [
            (r#""id":"ornek""#, r#""id":"baska""#),
            (r#""name":"Örnek""#, r#""name":"Başka""#),
            (
                r#""home":"https://ornek.org""#,
                r#""home":"https://www.ornek.org""#,
            ),
            (
                r#""hosts":["ornek.org"]"#,
                r#""hosts":["ornek.org","baska.org"]"#,
            ),
            (r#""document":"""#, r#""program":"""#),
            (r#""document":"""#, r#""document":"","video":"""#),
        ] {
            let r = RECIPE_TEXT.replace(from, to);
            assert_ne!(r, RECIPE_TEXT);
            wrong(&[OK[0], (RECIPE, r.as_bytes())]);
        }
    }

    #[test]
    fn an_icon_is_a_small_png() {
        assert_eq!(
            read(&zip(&and(&[(ICON, PNG)]))).unwrap().icon.as_deref(),
            Some(PNG)
        );
        wrong(&and(&[(ICON, b"<svg/>")]));
        let mut big = PNG.to_vec();
        big.resize(MAX_ICON + 1, 0);
        wrong(&and(&[(ICON, &big)]));
    }

    #[test]
    fn what_is_packed_can_be_read() {
        let all = files(&and(&[("lib/a.js", b"export const a = 1;"), (ICON, PNG)]));
        let bytes = pack(&all).unwrap();
        let p = read(&bytes).unwrap();
        assert_eq!(bytes, pack(&all).unwrap());
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("lib")).unwrap();
        std::fs::create_dir_all(dir.path().join("node_modules/x")).unwrap();
        for (n, b) in &all {
            std::fs::write(dir.path().join(n), b).unwrap();
        }
        std::fs::write(dir.path().join("node_modules/x/y.js"), "1").unwrap();
        std::fs::write(dir.path().join("notes.txt"), "1").unwrap();
        assert_eq!(read_folder(dir.path()).unwrap(), p);
        assert!(pack(&files(&OK[..1])).is_err());
    }
}
