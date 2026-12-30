//! Homebrew's casks: programs for the Mac, each with its maker's own address and mostly a sum.

use std::collections::HashMap;

use anyhow::Result;
use serde::Deserialize;
use serde_json::Value;

use super::{App, file_name, sha256};
use crate::hub::{FoundFile, address, tidy};

pub const LIST: &str = "https://formulae.brew.sh/api/cask.json";
/// How often each was installed in the last month.
pub const COUNTS: &str = "https://formulae.brew.sh/api/analytics/cask-install/30d.json";
pub const MAX: usize = 96 * 1024 * 1024;

#[derive(Deserialize)]
struct Cask {
    token: String,
    #[serde(default)]
    name: Vec<String>,
    desc: Option<String>,
    homepage: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    url_specs: Value,
    version: Option<String>,
    sha256: Option<String>,
    #[serde(default)]
    deprecated: bool,
    #[serde(default)]
    disabled: bool,
    #[serde(default)]
    depends_on: Value,
    /// What is different on other systems, by their names ("tahoe", "arm64_tahoe").
    #[serde(default)]
    variations: Value,
}

#[derive(Deserialize)]
struct Counts {
    items: Vec<Count>,
}
#[derive(Deserialize)]
struct Count {
    cask: String,
    count: String,
}

pub fn read(list: &[u8], counts: &[u8]) -> Result<Vec<App>> {
    let counts: HashMap<String, u64> = serde_json::from_slice::<Counts>(counts)
        .map(|c| {
            c.items
                .into_iter()
                .filter_map(|c| Some((c.cask, c.count.replace(',', "").parse().ok()?)))
                .collect()
        })
        .unwrap_or_default();
    let casks: Vec<Value> = serde_json::from_slice(list)?;
    // One that is written in a new way doesn't take the others with it.
    let casks = casks
        .into_iter()
        .filter_map(|v| serde_json::from_value::<Cask>(v).ok());
    Ok(casks.filter_map(|c| one(c, &counts)).collect())
}

fn one(c: Cask, counts: &HashMap<String, u64>) -> Option<App> {
    if c.deprecated || c.disabled || c.token.starts_with("font-") {
        return None;
    }
    // Fetched by more than an address.
    if ["using", "data", "cookies", "branch"]
        .iter()
        .any(|k| c.url_specs.get(k).is_some())
    {
        return None;
    }
    let mut name = tidy(c.name.first().unwrap_or(&c.token));
    // "obs@beta" has the same name as "obs".
    if let Some((_, other)) = c.token.split_once('@')
        && !name.to_lowercase().contains(other)
    {
        name = format!("{name} ({other})");
    }
    let url = address(c.url.as_deref()?);
    if url.is_empty() {
        return None;
    }
    // "1.2.3,456": what follows the comma is only for the address.
    let version = c.version.unwrap_or_default();
    let version = match version.split(',').next() {
        Some("latest") | None => String::new(),
        Some(v) => v.to_string(),
    };
    let browser = matches!(
        c.url_specs.get("user_agent").and_then(Value::as_str),
        Some(":fake" | ":browser")
    );
    let file = |url: &str, sum: &str, arch: &str| FoundFile {
        name: file_name(url, &name, &version, ""),
        url: url.into(),
        checksum: sha256(sum),
        system: "mac".into(),
        arch: arch.into(),
        browser,
        ..Default::default()
    };
    let sum = c.sha256.unwrap_or_default();
    // The list is written for a Mac with Apple's processor; the variations of the systems without
    // "arm64" are for Intel, and all of them have the same file.
    let intel = c.variations.as_object().and_then(|v| {
        v.iter()
            .filter(|(k, _)| !k.starts_with("arm64") && !k.ends_with("linux"))
            .find_map(|(_, v)| {
                let u = address(v.get("url")?.as_str()?);
                let sum = v.get("sha256").and_then(Value::as_str).unwrap_or(&sum);
                (!u.is_empty() && u != url).then(|| (u, sum.to_string()))
            })
    });
    let only = c.depends_on.pointer("/arch/0/type").and_then(Value::as_str);
    let files = match (intel, only) {
        (Some((u, s)), _) => vec![file(&url, &sum, "arm64"), file(&u, &s, "x64")],
        (None, Some("arm")) => vec![file(&url, &sum, "arm64")],
        (None, Some("intel")) => vec![file(&url, &sum, "x64")],
        (None, _) => vec![file(&url, &sum, "")],
    };
    // The picture of the project's owner stands for the program.
    let thumb = url
        .strip_prefix("https://github.com/")
        .and_then(|r| r.split('/').next())
        .map(|owner| format!("https://github.com/{owner}.png?size=200"))
        .unwrap_or_default();
    Some(App {
        rank: counts.get(&c.token).copied().unwrap_or(0),
        also: c
            .name
            .iter()
            .skip(1)
            .map(|n| tidy(n))
            .chain([c.token.replace('-', " ")])
            .collect(),
        id: c.token,
        note: tidy(&c.desc.unwrap_or_default()),
        page: address(&c.homepage.unwrap_or_default()),
        name,
        version,
        thumb,
        files,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn casks_become_programs_with_a_file_for_each_processor() {
        let sum = "ab".repeat(32);
        let list = json!([
            {"token": "obs", "name": ["OBS", "OBS Studio"], "desc": "Records", "homepage": "https://obsproject.com/",
             "url": "https://cdn.obsproject.com/obs-macos-apple.dmg", "url_specs": {}, "version": "33.0.3,7", "sha256": sum,
             "variations": {
                "arm64_ventura": {"url": "https://cdn.obsproject.com/old.dmg"},
                "tahoe": {"url": "https://cdn.obsproject.com/obs-macos-intel.dmg", "sha256": "cd".repeat(32)},
                "x86_64_linux": {"url": "https://cdn.obsproject.com/obs.deb"}}},
            {"token": "chrome", "name": ["Google Chrome"], "url": "https://dl.google.com/latest", "version": "latest", "sha256": "no_check"},
            {"token": "font-inter", "name": ["Inter"], "url": "https://a.org/inter.zip", "version": "1", "sha256": sum},
            {"token": "gone", "name": ["Gone"], "url": "https://a.org/gone.zip", "version": "1", "sha256": sum, "disabled": true},
            {"token": "obs@beta", "name": ["OBS"], "url": "https://a.org/beta.dmg", "url_specs": {"user_agent": ":fake"}, "version": "34", "sha256": sum},
            {"token": "odd", "name": "not a list"}
        ]);
        let counts = json!({"items": [{"cask": "obs", "count": "31,204"}]});
        let apps = read(list.to_string().as_bytes(), counts.to_string().as_bytes()).unwrap();
        assert_eq!(apps.len(), 3);
        assert_eq!(apps[2].name, "OBS (beta)");
        let (obs, chrome) = (&apps[0], &apps[1]);
        assert!(apps[2].files[0].browser && !obs.files[0].browser);
        assert_eq!((obs.version.as_str(), obs.rank), ("33.0.3", 31204));
        assert_eq!(
            obs.files
                .iter()
                .map(|f| (f.name.as_str(), f.arch.as_str()))
                .collect::<Vec<_>>(),
            [
                ("obs-macos-apple.dmg", "arm64"),
                ("obs-macos-intel.dmg", "x64")
            ]
        );
        assert_eq!(obs.files[1].checksum, format!("sha256:{}", "cd".repeat(32)));
        assert_eq!(chrome.files[0].name, "Google Chrome");
        assert_eq!(
            (chrome.files[0].checksum.as_str(), chrome.version.as_str()),
            ("", "")
        );
        assert!(read(b"[]", b"broken").unwrap().is_empty());
    }
}
