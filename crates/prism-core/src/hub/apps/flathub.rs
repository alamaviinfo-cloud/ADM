//! Flathub: programs for Linux. What is downloaded is a small `.flatpakref`, which the system's
//! own software centre opens and installs from.

use anyhow::{Result, anyhow};
use serde_json::{Value, json};

use super::App;
use crate::hub::recipe::{PAGE, text};
use crate::hub::{FoundFile, SILENT, address, tidy};

pub const SEARCH: &str = "https://flathub.org/api/v2/search";

pub fn question(words: &str, page: usize) -> Value {
    json!({ "query": words, "hits_per_page": PAGE, "page": page.max(1) })
}

pub fn read(answer: &[u8]) -> Result<Vec<App>> {
    let v: Value = serde_json::from_slice(answer).map_err(|_| anyhow!(SILENT))?;
    let hits = v.get("hits").and_then(Value::as_array);
    let one = |h: &Value| {
        let get = |k: &str| h.get(k).and_then(text).unwrap_or_default();
        let id = get("app_id");
        // It becomes part of an address.
        let fine = !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
        fine.then(|| App {
            name: tidy(&get("name")),
            by: tidy(&get("developer_name")),
            note: tidy(&get("summary")),
            license: get("project_license"),
            thumb: address(&get("icon")),
            page: format!("https://flathub.org/apps/{id}"),
            files: vec![FoundFile {
                name: format!("{id}.flatpakref"),
                url: format!("https://dl.flathub.org/repo/appstream/{id}.flatpakref"),
                system: "linux".into(),
                ..Default::default()
            }],
            id,
            ..Default::default()
        })
    };
    Ok(hits
        .map(|l| l.iter().filter_map(one).collect())
        .unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_its_flatpakref() {
        let a = read(
            json!({"hits": [
                {"app_id": "org.videolan.VLC", "name": "VLC", "summary": "Plays it", "developer_name": "VideoLAN et al.",
                 "project_license": "GPL-2.0+", "icon": "https://dl.flathub.org/media/vlc.png"},
                {"app_id": "../x", "name": "No"}
            ]})
            .to_string()
            .as_bytes(),
        )
        .unwrap();
        assert_eq!(a.len(), 1);
        assert_eq!(
            a[0].files[0].url,
            "https://dl.flathub.org/repo/appstream/org.videolan.VLC.flatpakref"
        );
        assert!(read(b"{}").unwrap().is_empty() && read(b"<html>").is_err());
    }
}
