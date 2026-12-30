//! F-Droid: free programs for Android phones, built by F-Droid itself.

use std::collections::HashMap;

use anyhow::Result;
use serde::Deserialize;

use super::{App, sha256};
use crate::hub::{FoundFile, address, tidy};

pub const LIST: &str = "https://f-droid.org/repo/index-v2.json";
pub const MAX: usize = 192 * 1024 * 1024;
const REPO: &str = "https://f-droid.org/repo";

type Words<T> = HashMap<String, T>;

#[derive(Deserialize)]
struct Index {
    packages: HashMap<String, Package>,
}
#[derive(Deserialize)]
struct Package {
    metadata: About,
    #[serde(default)]
    versions: HashMap<String, Version>,
}
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct About {
    name: Words<String>,
    summary: Words<String>,
    icon: Words<Part>,
    license: Option<String>,
    author_name: Option<String>,
    last_updated: u64,
    preferred_signer: Option<String>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Part {
    name: String,
    sha256: String,
    size: Option<u64>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Version {
    file: Part,
    manifest: Manifest,
    /// "Beta", when it isn't for everybody.
    #[serde(default)]
    release_channels: Vec<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    #[serde(default)]
    version_name: String,
    version_code: u64,
    #[serde(default)]
    nativecode: Vec<String>,
    #[serde(default)]
    signer: Signer,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Signer {
    sha256: Vec<String>,
}

/// The English one, or any.
fn english<T>(mut w: Words<T>) -> Option<T> {
    let key = ["en-US", "en", "en-GB"]
        .into_iter()
        .find(|k| w.contains_key(*k))
        .map(str::to_string)
        .or_else(|| w.keys().min().cloned())?;
    w.remove(&key)
}

pub fn read(list: &[u8]) -> Result<Vec<App>> {
    let index: Index = serde_json::from_slice(list)?;
    Ok(index
        .packages
        .into_iter()
        .filter_map(|(id, p)| one(id, p))
        .collect())
}

fn one(id: String, p: Package) -> Option<App> {
    let signer = p.metadata.preferred_signer.clone();
    let mut versions: Vec<Version> = p
        .versions
        .into_values()
        .filter(|v| v.release_channels.is_empty())
        // An update has to be signed as the installed one is; F-Droid says which signature.
        .filter(|v| {
            signer.as_ref().is_none_or(|s| {
                v.manifest.signer.sha256.is_empty() || v.manifest.signer.sha256.contains(s)
            })
        })
        .collect();
    versions.sort_by_key(|v| std::cmp::Reverse(v.manifest.version_code));
    let newest = versions.first()?.manifest.version_name.clone();
    let mut files: Vec<FoundFile> = Vec::new();
    // One version has a file for each processor.
    for v in versions
        .iter()
        .filter(|v| v.manifest.version_name == newest)
    {
        let arch = match v.manifest.nativecode.as_slice() {
            [one] => match one.as_str() {
                "arm64-v8a" => "arm64",
                "armeabi-v7a" | "armeabi" => "arm",
                "x86_64" => "x64",
                "x86" => "x86",
                _ => "other",
            },
            _ => "",
        };
        if files.iter().any(|f| f.arch == arch) || !v.file.name.starts_with('/') {
            continue;
        }
        files.push(FoundFile {
            name: v.file.name.trim_start_matches('/').into(),
            url: address(&format!("{REPO}{}", v.file.name)),
            size: v.file.size,
            checksum: sha256(&v.file.sha256),
            system: "android".into(),
            arch: arch.into(),
            ..Default::default()
        });
    }
    files.retain(|f| !f.url.is_empty());
    if files.is_empty() {
        return None;
    }
    let m = p.metadata;
    let icon = english(m.icon).filter(|i| i.name.starts_with('/'));
    Some(App {
        name: tidy(&english(m.name).unwrap_or_else(|| id.clone())),
        also: vec![id.replace('.', " ")],
        by: tidy(&m.author_name.unwrap_or_default()),
        note: tidy(&english(m.summary).unwrap_or_default()),
        license: m.license.unwrap_or_default(),
        version: newest,
        page: format!("https://f-droid.org/packages/{id}/"),
        thumb: icon
            .map(|i| address(&format!("{REPO}{}", i.name)))
            .unwrap_or_default(),
        // Nobody counts installs here; what is still worked on comes first.
        rank: m.last_updated / 86_400_000,
        id,
        files,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_newest_finished_version_has_a_file_for_each_processor() {
        let v = |name: &str, code: u64, native: &[&str], beta: bool, signer: &str| {
            json!({"file": {"name": format!("/org.vlc_{code}.apk"), "sha256": "ab".repeat(32), "size": 5},
                   "releaseChannels": if beta { json!(["Beta"]) } else { json!([]) },
                   "manifest": {"versionName": name, "versionCode": code, "nativecode": native, "signer": {"sha256": [signer]}}})
        };
        let index = json!({"repo": {}, "packages": {
            "org.vlc": {
                "metadata": {"name": {"en-US": "VLC", "tr": "VLC"}, "summary": {"de": "Spielt"}, "license": "GPL-3.0-only",
                             "lastUpdated": 1792186385612u64, "preferredSigner": "s1", "icon": {"en-US": {"name": "/org.vlc/icon.png"}}},
                "versions": {"a": v("3.8b", 40, &[], true, "s1"), "b": v("3.7", 32, &["x86_64"], false, "s1"),
                             "c": v("3.7", 31, &["arm64-v8a"], false, "s1"), "d": v("3.6", 21, &[], false, "s1"),
                             "e": v("9.9", 99, &[], false, "other")}},
            "org.empty": {"metadata": {}, "versions": {}}
        }});
        let apps = read(index.to_string().as_bytes()).unwrap();
        assert_eq!(apps.len(), 1);
        let a = &apps[0];
        assert_eq!(
            (a.name.as_str(), a.note.as_str(), a.version.as_str()),
            ("VLC", "Spielt", "3.7")
        );
        assert_eq!(a.thumb, "https://f-droid.org/repo/org.vlc/icon.png");
        assert_eq!(
            a.files
                .iter()
                .map(|f| (f.name.as_str(), f.arch.as_str()))
                .collect::<Vec<_>>(),
            [("org.vlc_32.apk", "x64"), ("org.vlc_31.apk", "arm64")]
        );
    }
}
