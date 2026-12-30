//! winget's community catalog, kept by Microsoft: programs for Windows. The list is a database in
//! a package; what a version consists of is a small text in its public repository.

use std::io::{Cursor, Read};

use anyhow::{Result, ensure};

use super::{App, file_name, sha256};
use crate::hub::{FoundFile, address};

pub const LIST: &str = "https://cdn.winget.microsoft.com/cache/source2.msix";
pub const MAX: usize = 64 * 1024 * 1024;
pub const MAX_PART: usize = 2 * 1024 * 1024;
const MAX_DATABASE: u64 = 256 * 1024 * 1024;
const TEXTS: &str = "https://raw.githubusercontent.com/microsoft/winget-pkgs/master/manifests";

pub fn read(pack: &[u8]) -> Result<Vec<App>> {
    let mut zip = zip::ZipArchive::new(Cursor::new(pack))?;
    let part = zip.by_name("Public/index.db")?;
    ensure!(part.size() <= MAX_DATABASE, "too large");
    let mut file = tempfile()?;
    std::io::copy(&mut part.take(MAX_DATABASE), &mut file.1)?;
    let read = read_database(&file.0);
    drop(file.1);
    let _ = std::fs::remove_file(&file.0);
    read
}

/// SQLite reads files, not memory.
fn tempfile() -> Result<(std::path::PathBuf, std::fs::File)> {
    let path = std::env::temp_dir().join(format!("adm-{}.db", uuid::Uuid::new_v4()));
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    Ok((path, file))
}

fn read_database(path: &std::path::Path) -> Result<Vec<App>> {
    use rusqlite::{Connection, OpenFlags};
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    // Joined here: the database has no index for asking a program's tags one by one.
    let mut tags: std::collections::HashMap<i64, String> = std::collections::HashMap::new();
    let mut rows =
        db.prepare("SELECT m.package, t.tag FROM tags2 t JOIN tags2_map m ON m.tag = t.rowid")?;
    for tag in rows.query_map([], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))? {
        let (package, tag) = tag?;
        let all = tags.entry(package).or_default();
        all.push(' ');
        all.push_str(&tag);
    }
    let mut rows =
        db.prepare("SELECT id, name, coalesce(moniker, ''), latest_version, rowid FROM packages")?;
    let apps = rows
        .query_map([], |r| {
            let id: String = r.get(0)?;
            let moniker: String = r.get(2)?;
            Ok(App {
                // Until it is opened, the maker's name in the id is all there is.
                by: id.split('.').next().unwrap_or_default().into(),
                name: r.get(1)?,
                version: r.get(3)?,
                tags: tags.remove(&r.get(4)?).unwrap_or_default(),
                // Somebody gave it a short name: more people look for it.
                rank: u64::from(!moniker.is_empty()),
                also: [moniker, id.replace('.', " ")]
                    .into_iter()
                    .filter(|n| !n.is_empty())
                    .collect(),
                page: format!(
                    "https://github.com/microsoft/winget-pkgs/tree/master/manifests/{}",
                    way(&id)
                ),
                id,
                ..Default::default()
            })
        })?
        .filter_map(Result::ok)
        .collect();
    Ok(apps)
}

/// "VideoLAN.VLC" is kept in "v/VideoLAN/VLC".
fn way(id: &str) -> String {
    let first = id.chars().next().unwrap_or('_').to_lowercase();
    format!("{first}/{}", id.replace('.', "/"))
}

/// Where the texts about a version begin, or nothing for what can't be an id.
pub fn folder(id: &str, version: &str) -> Option<String> {
    let fine = |s: &str| {
        !s.is_empty()
            && s.len() <= 200
            && !s.contains("..")
            && !s.starts_with('.')
            && !s
                .chars()
                .any(|c| c.is_control() || "/\\?#%:*\"<>|".contains(c))
    };
    (fine(id) && fine(version)).then(|| {
        let encode = |s: &str| {
            percent_encoding::utf8_percent_encode(s, percent_encoding::CONTROLS)
                .to_string()
                .replace(' ', "%20")
        };
        format!(
            "{TEXTS}/{}/{}/{}",
            encode(&way(id)),
            encode(version),
            encode(id)
        )
    })
}

/// A value without the quotes around it and the note behind it.
fn bare(s: &str) -> String {
    let s = s.trim();
    for q in ['\'', '"'] {
        if let Some(rest) = s.strip_prefix(q) {
            return rest.split(q).next().unwrap_or_default().into();
        }
    }
    s.split(" #").next().unwrap_or_default().trim().into()
}

/// `Key: value` at the beginning of a line. These texts are written by one tool in one way, so
/// this is all of YAML that is needed.
pub fn value(text: &str, key: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.strip_prefix(key)?.strip_prefix(':'))
        .map(bare)
        // "|-" begins a text of several lines.
        .filter(|v| !v.is_empty() && !matches!(v.as_str(), "|" | "|-" | ">" | ">-"))
}

/// The files in a version's installer text.
pub fn files(text: &str, name: &str, version: &str) -> Vec<FoundFile> {
    let all = value(text, "InstallerType").unwrap_or_default();
    let mut list: Vec<Vec<(String, String)>> = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        if !line.starts_with([' ', '-']) {
            inside = line.trim_end() == "Installers:";
            continue;
        }
        if !inside {
            continue;
        }
        // "- Architecture: x64" begins a file, "  InstallerUrl: …" is part of it, and what is
        // further in belongs to something else.
        let part = if let Some(rest) = line.strip_prefix("- ") {
            list.push(Vec::new());
            rest
        } else if let Some(rest) = line
            .strip_prefix("  ")
            .filter(|r| !r.starts_with([' ', '-']))
        {
            rest
        } else {
            continue;
        };
        if let (Some(f), Some((k, v))) = (list.last_mut(), part.split_once(':')) {
            f.push((k.trim().into(), bare(v)));
        }
    }
    let mut files: Vec<FoundFile> = Vec::new();
    for f in &list {
        let get = |key: &str| {
            f.iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.as_str())
                .unwrap_or_default()
        };
        let url = address(get("InstallerUrl"));
        // The same file for one person or for everybody is one file.
        if url.is_empty() || files.iter().any(|f| f.url == url) {
            continue;
        }
        let ending = match Some(get("InstallerType"))
            .filter(|t| !t.is_empty())
            .unwrap_or(&all)
        {
            "msi" | "wix" => "msi",
            "msix" => "msix",
            "appx" => "appx",
            "zip" => "zip",
            _ => "exe",
        };
        files.push(FoundFile {
            name: file_name(&url, name, version, ending),
            checksum: sha256(get("InstallerSha256")),
            url,
            system: "windows".into(),
            arch: match get("Architecture") {
                "neutral" => "",
                a => a,
            }
            .into(),
            ..Default::default()
        });
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    const VLC: &str = "# Created by komac\n\nPackageIdentifier: VideoLAN.VLC\nInstallerType: nullsoft\nFileExtensions:\n- '264'\n- 3g2\nInstallers:\n- Architecture: x86\n  InstallerUrl: https://download.videolan.org/vlc-3.0.24-win32.exe\n  InstallerSha256: ABABABABABABABABABABABABABABABABABABABABABABABABABABABABABABABAB\n  Scope: user\n- Architecture: x86\n  InstallerUrl: https://download.videolan.org/vlc-3.0.24-win32.exe\n  Scope: machine\n- InstallerLocale: en-US\n  Architecture: x64\n  InstallerType: wix # its own\n  InstallerUrl: 'https://download.videolan.org/get?id=9'\n  AppsAndFeaturesEntries:\n  - DisplayName: VLC\n    InstallerUrl: https://evil.example/\n  InstallerSha256: short\nManifestType: installer\n";

    #[test]
    fn a_version_text_gives_its_files() {
        let f = files(VLC, "VLC media player", "3.0.24");
        let short: Vec<_> = f
            .iter()
            .map(|f| (f.name.as_str(), f.arch.as_str(), f.checksum.len()))
            .collect();
        assert_eq!(
            short,
            [
                ("vlc-3.0.24-win32.exe", "x86", 71),
                ("VLC media player 3.0.24.msi", "x64", 0)
            ]
        );
        assert_eq!(f[1].url, "https://download.videolan.org/get?id=9");
        assert_eq!(value(VLC, "InstallerType").as_deref(), Some("nullsoft"));
        assert_eq!(value("Description: |-\n  x", "Description"), None);
    }

    #[test]
    fn ids_lead_to_their_folder_and_nowhere_else() {
        assert_eq!(
            folder("VideoLAN.VLC", "3.0.24").unwrap(),
            format!("{TEXTS}/v/VideoLAN/VLC/3.0.24/VideoLAN.VLC")
        );
        for (id, v) in [
            ("a/../b", "1"),
            ("a..b", "1"),
            ("A.B", "../1"),
            ("", "1"),
            ("A.B", "1?x"),
        ] {
            assert_eq!(folder(id, v), None, "{id} {v}");
        }
    }

    #[test]
    fn the_list_is_read_from_its_package() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index.db");
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE packages(rowid INTEGER PRIMARY KEY, id TEXT, name TEXT, moniker TEXT, latest_version TEXT);
             CREATE TABLE tags2(rowid INTEGER PRIMARY KEY, tag TEXT);
             CREATE TABLE tags2_map(tag INT, package INT);
             INSERT INTO packages VALUES (1, 'VideoLAN.VLC', 'VLC media player', 'vlc', '3.0.24'), (2, 'A.B', 'B', NULL, '1');
             INSERT INTO tags2 VALUES (1, 'player'), (2, 'video'); INSERT INTO tags2_map VALUES (1, 1), (2, 1);",
        )
        .unwrap();
        drop(db);
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("Public/index.db", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&std::fs::read(&path).unwrap()).unwrap();
        let apps = read(&zip.finish().unwrap().into_inner()).unwrap();
        assert_eq!(apps.len(), 2);
        assert_eq!(
            (apps[0].by.as_str(), apps[0].version.as_str(), apps[0].rank),
            ("VideoLAN", "3.0.24", 1)
        );
        assert!(apps[0].tags.contains("video") && apps[1].tags.is_empty());
    }
}
