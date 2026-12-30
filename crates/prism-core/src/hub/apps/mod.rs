//! Programs: the catalogs people install from on each system, asked for a file to download.
//!
//! A catalog that is one large file is fetched whole, made small and kept on this computer, so
//! the words looked for stay here. A file always comes from where the catalog says its maker
//! has it, with the sum the catalog gives.

mod brew;
mod fdroid;
mod flathub;
pub mod system;
mod winget;

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use url::Url;

use super::recipe::PAGE;
use super::{Ask, Found, FoundFile, License, NOT_A_SOURCE, Opened, SILENT, address, plain};
use crate::manager::Core;

pub const KIND: &str = "program";

/// A catalog of one system's programs.
pub struct Shop {
    pub id: &'static str,
    pub name: &'static str,
    pub home: &'static str,
    pub hosts: &'static [&'static str],
    pub system: &'static str,
    /// How long its list is good for; `None`: the site is asked for every search.
    days: Option<u64>,
}

pub const SHOPS: [Shop; 4] = [
    Shop {
        id: "homebrew",
        name: "Homebrew",
        home: "https://brew.sh",
        hosts: &["brew.sh"],
        system: "mac",
        days: Some(1),
    },
    Shop {
        id: "winget",
        name: "winget",
        home: "https://learn.microsoft.com/windows/package-manager/",
        hosts: &["cdn.winget.microsoft.com", "raw.githubusercontent.com"],
        system: "windows",
        days: Some(1),
    },
    Shop {
        id: "flathub",
        name: "Flathub",
        home: "https://flathub.org",
        hosts: &["flathub.org"],
        system: "linux",
        days: None,
    },
    Shop {
        id: "fdroid",
        name: "F-Droid",
        home: "https://f-droid.org",
        hosts: &["f-droid.org"],
        system: "android",
        days: Some(7),
    },
];

pub fn shop(id: &str) -> Option<&'static Shop> {
    SHOPS.iter().find(|s| s.id == id)
}

/// A program as it is kept from a catalog.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct App {
    id: String,
    name: String,
    /// Other names people know it by.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    also: Vec<String>,
    by: String,
    note: String,
    /// Words it is found by that aren't shown.
    #[serde(skip_serializing_if = "String::is_empty")]
    tags: String,
    version: String,
    license: String,
    page: String,
    thumb: String,
    /// The larger, the more people have it (or the newer it is, where nobody counts).
    rank: u64,
    /// Empty: they are asked for when it is opened.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    files: Vec<FoundFile>,
}

/// Letters and digits only: "Libre Office" and "LibreOffice" are one name.
fn squash(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// How well a program fits the words, the smaller the better; `None`: not at all.
fn fit(app: &App, words: &str) -> Option<u8> {
    let whole = squash(words);
    let names: Vec<String> = std::iter::once(&app.name)
        .chain(&app.also)
        .map(|n| plain(n))
        .collect();
    let flat: Vec<String> = names.iter().map(|n| squash(n)).collect();
    if !whole.is_empty() {
        if flat.contains(&whole) {
            return Some(0);
        }
        if flat.iter().any(|n| n.starts_with(&whole)) {
            return Some(1);
        }
    }
    // A short word has to begin one: "obs" isn't in "jobs".
    let has = |text: &str, w: &str| {
        text.split(|c: char| !c.is_alphanumeric())
            .any(|t| t.starts_with(w))
            || (w.chars().count() >= 4 || !w.is_ascii()) && text.contains(w)
    };
    let all = |text: &str| words.split_whitespace().all(|w| has(text, w));
    let name = names.join(" ");
    if all(&name) || whole.chars().count() >= 4 && flat.iter().any(|n| n.contains(&whole)) {
        return Some(2);
    }
    let shown = format!("{name} {} {}", plain(&app.by), plain(&app.note));
    if all(&shown) {
        return Some(3);
    }
    all(&format!("{shown} {}", plain(&app.tags))).then_some(4)
}

/// One page of the programs that fit, the best first.
fn look(apps: Vec<App>, words: &str, page: usize) -> Vec<App> {
    let words = plain(words);
    let mut hits: Vec<(u8, App)> = apps
        .into_iter()
        .filter_map(|a| Some((fit(&a, &words)?, a)))
        .collect();
    // Whether the words begin a name matters less than how many people have the program:
    // "chrome" is Google Chrome.
    hits.sort_by_cached_key(|(f, a)| {
        (
            if *f == 2 { 1 } else { *f },
            std::cmp::Reverse(a.rank),
            *f,
            a.name.len(),
            a.name.clone(),
        )
    });
    hits.into_iter()
        .map(|(_, a)| a)
        .skip(page.saturating_sub(1) * PAGE)
        .take(PAGE)
        .collect()
}

fn found(shop: &Shop, a: App) -> Found {
    let own = system::arrange(a.files, shop.system, &a.name);
    Found {
        source: shop.id.into(),
        kind: KIND.into(),
        system: shop.system.into(),
        by: a.by,
        note: a.note,
        version: a.version,
        license: License::read("", &a.license),
        thumb: a.thumb,
        page: a.page,
        file: own.first().map(|f| f.url.clone()).unwrap_or_default(),
        // What this program is called in its catalog, to ask for its files.
        files: if own.is_empty() { a.id } else { String::new() },
        title: a.name,
        own,
        ..Default::default()
    }
}

/// A file's name from its address, or the program's when the address says nothing.
fn file_name(url: &str, name: &str, version: &str, ending: &str) -> String {
    match super::pick::last_part(url).filter(|n| system::is_program(n)) {
        Some(n) => n,
        None if ending.is_empty() => format!("{name} {version}").trim().into(),
        None => format!("{} {version}.{ending}", name.trim()).replace(" .", "."),
    }
}

/// "sha256:…" when `sum` is one.
fn sha256(sum: &str) -> String {
    let sum = sum.trim();
    if sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit()) {
        format!("sha256:{}", sum.to_ascii_lowercase())
    } else {
        String::new()
    }
}

/// Reads something large away from the threads that everything else runs on.
async fn apart<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| anyhow!(SILENT))?
}

impl Core {
    fn catalog_path(&self, shop: &Shop) -> PathBuf {
        self.0
            .data_dir
            .join("hub")
            .join(format!("{}.json", shop.id))
    }

    /// A page a shop keeps its list on.
    async fn shop_get(&self, shop: &'static Shop, url: &str, max: usize) -> Result<Vec<u8>> {
        let ask = Ask {
            max,
            within: Duration::from_secs(300),
            packed: true,
            body: None,
        };
        let own = |u: &Url| {
            super::recipe::open_address(u)
                && u.host_str().is_some_and(|h| {
                    shop.hosts
                        .iter()
                        .any(|s| h == *s || h.ends_with(&format!(".{s}")))
                })
        };
        let (_, body) = self.hub_ask(&Url::parse(url)?, ask, own).await?;
        Ok(body)
    }

    /// Fetches a shop's whole list and makes it small.
    async fn fetch_catalog(&self, shop: &'static Shop) -> Result<Vec<App>> {
        let apps = match shop.id {
            "homebrew" => {
                let list = self.shop_get(shop, brew::LIST, brew::MAX).await?;
                // Without the numbers the list still works, only in a worse order.
                let counts = self.shop_get(shop, brew::COUNTS, brew::MAX).await;
                apart(move || brew::read(&list, counts.as_deref().unwrap_or_default())).await?
            }
            "winget" => {
                let pack = self.shop_get(shop, winget::LIST, winget::MAX).await?;
                apart(move || winget::read(&pack)).await?
            }
            "fdroid" => {
                let list = self.shop_get(shop, fdroid::LIST, fdroid::MAX).await?;
                apart(move || fdroid::read(&list)).await?
            }
            _ => bail!(NOT_A_SOURCE),
        };
        if apps.is_empty() {
            bail!(SILENT);
        }
        Ok(apps)
    }

    /// A shop's list: the kept one while it is new enough, or when a new one can't be had.
    async fn catalog(&self, shop: &'static Shop, days: u64) -> Result<Vec<App>> {
        // Two searches at once don't fetch it twice.
        static ONE: [tokio::sync::Mutex<()>; SHOPS.len()] =
            [const { tokio::sync::Mutex::const_new(()) }; SHOPS.len()];
        let place = SHOPS.iter().position(|s| s.id == shop.id).unwrap_or(0);
        let _one = ONE[place].lock().await;

        let path = self.catalog_path(shop);
        let age = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .map(|t| t.elapsed().unwrap_or_default());
        let kept = {
            let path = path.clone();
            move || -> Result<Vec<App>> { Ok(serde_json::from_slice(&std::fs::read(path)?)?) }
        };
        if age.is_some_and(|a| a < Duration::from_secs(days * 86_400))
            && let Ok(apps) = apart(kept.clone()).await
        {
            return Ok(apps);
        }
        match self.fetch_catalog(shop).await {
            Ok(apps) => {
                let keep = apps.clone();
                let kept = apart(move || {
                    let dir = path.parent().ok_or_else(|| anyhow!("no folder"))?;
                    std::fs::create_dir_all(dir)?;
                    let new = path.with_extension("new");
                    std::fs::write(&new, serde_json::to_vec(&keep)?)?;
                    Ok(std::fs::rename(new, path)?)
                });
                if let Err(e) = kept.await {
                    tracing::warn!("{} can't be kept: {e:#}", shop.name);
                }
                Ok(apps)
            }
            Err(e) => apart(kept).await.map_err(|_| e),
        }
    }

    /// One page of a shop's programs for these words.
    pub(super) async fn shop_search(
        &self,
        shop: &'static Shop,
        words: &str,
        page: usize,
    ) -> Result<Vec<Found>> {
        let apps = match shop.days {
            Some(days) => {
                let apps = self.catalog(shop, days).await?;
                let words = words.to_string();
                apart(move || Ok(look(apps, &words, page))).await?
            }
            None => {
                let ask = Ask {
                    body: Some(flathub::question(words, page)),
                    ..Default::default()
                };
                let own = |u: &Url| u.host_str() == Some("flathub.org") && u.scheme() == "https";
                let (_, answer) = self
                    .hub_ask(&Url::parse(flathub::SEARCH)?, ask, own)
                    .await?;
                flathub::read(&answer)?
            }
        };
        Ok(apps.into_iter().map(|a| found(shop, a)).collect())
    }

    /// The files of a program whose catalog names them only when asked, and what it says more.
    pub(super) async fn shop_files(&self, shop: &'static Shop, f: &Found) -> Result<Opened> {
        if shop.id != "winget" {
            bail!(NOT_A_SOURCE);
        }
        let base = winget::folder(&f.files, &f.version).ok_or_else(|| anyhow!(NOT_A_SOURCE))?;
        let installer = format!("{base}.installer.yaml");
        let about = format!("{base}.locale.en-US.yaml");
        let (files, about) = tokio::join!(
            self.shop_get(shop, &installer, winget::MAX_PART),
            self.shop_get(shop, &about, winget::MAX_PART),
        );
        let files = winget::files(&String::from_utf8_lossy(&files?), &f.title, &f.version);
        let mut opened = Opened {
            files: system::arrange(files, shop.system, &f.title),
            ..Default::default()
        };
        // Some are only described in another language; the file is what matters.
        if let Ok(about) = about {
            let about = String::from_utf8_lossy(&about);
            let get = |key: &str| winget::value(&about, key).unwrap_or_default();
            opened.license = License::read(&get("LicenseUrl"), &get("License"));
            opened.note = get("ShortDescription");
            opened.by = get("Publisher");
            opened.page = Some(address(&get("PackageUrl")))
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| address(&get("PublisherUrl")));
        }
        Ok(opened)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, also: &[&str], note: &str, rank: u64) -> App {
        App {
            id: name.into(),
            name: name.into(),
            also: also.iter().map(|s| s.to_string()).collect(),
            note: note.into(),
            rank,
            ..Default::default()
        }
    }

    fn names(words: &str) -> Vec<String> {
        let all = vec![
            app("Jellyfin VLC Bridge", &[], "Opens films", 3),
            app("VLC media player", &["vlc"], "Multimedia player", 900),
            app("LibreOffice", &["libreoffice"], "Office suite", 700),
            app("Jobs", &["jobs"], "Finds work", 5000),
            app("OBS", &["obs"], "Records the screen", 800),
            app("Chrome Remote Desktop", &[], "", 5),
            app("Google Chrome", &[], "", 9000),
            app("Shotcut", &[], "Video editor", 60),
            app("DaVinci Resolve", &[], "Edits video", 90),
        ];
        look(all, words, 1).into_iter().map(|a| a.name).collect()
    }

    #[test]
    fn the_program_itself_comes_first() {
        assert_eq!(names("vlc"), ["VLC media player", "Jellyfin VLC Bridge"]);
        assert_eq!(names("Libre Office"), ["LibreOffice"]);
        assert_eq!(names("obs"), ["OBS"]);
        assert_eq!(names("chrome"), ["Google Chrome", "Chrome Remote Desktop"]);
        assert_eq!(names("video edit"), ["DaVinci Resolve", "Shotcut"]);
        assert!(names("photoshop").is_empty());
    }

    #[test]
    fn a_file_without_a_telling_address_is_named_after_its_program() {
        assert_eq!(
            file_name("https://a.b/x/Foo.dmg?x=1", "Foo", "2", ""),
            "Foo.dmg"
        );
        assert_eq!(file_name("https://a.b/latest", "Foo", "2.1", ""), "Foo 2.1");
        assert_eq!(
            file_name("https://a.b/?id=3", "Foo", "2.1", "msi"),
            "Foo 2.1.msi"
        );
        assert_eq!(sha256("no_check"), "");
    }
}
