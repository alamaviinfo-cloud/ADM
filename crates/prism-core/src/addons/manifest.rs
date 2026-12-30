//! What an add-on says about itself, `adm-addon.json`: who made it, what it is for and the only
//! sites it asks.

use std::collections::{BTreeMap, HashSet};

use anyhow::{Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{BAD, NEWER};
use crate::hub::recipe::{KINDS, check_card};

/// The version of the add-on format this ADM knows.
pub const API: u32 = 1;

/// A text in several languages; English is always there.
pub type Texts = BTreeMap<String, String>;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub api: u32,
    pub author: String,
    pub home: String,
    pub license: String,
    pub about: Texts,
    pub hosts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourcePart>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screens: Vec<ScreenPart>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<SettingPart>,
}

/// It finds works for Discover, of these kinds.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourcePart {
    pub kinds: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScreenPart {
    pub id: String,
    pub title: Texts,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingPart {
    pub id: String,
    #[serde(rename = "type")]
    pub sort: SettingSort,
    pub label: Texts,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum SettingSort {
    Text,
    Choice,
    Switch,
    Secret,
}

impl SettingPart {
    /// What it is until the user chooses.
    pub fn usual(&self) -> Value {
        match self.sort {
            SettingSort::Choice => self.options.first().cloned().unwrap_or_default().into(),
            SettingSort::Switch => false.into(),
            SettingSort::Text | SettingSort::Secret => "".into(),
        }
    }

    pub fn takes(&self, value: &Value) -> bool {
        match (self.sort, value) {
            (SettingSort::Choice, Value::String(s)) => self.options.contains(s),
            (SettingSort::Switch, Value::Bool(_)) => true,
            (SettingSort::Text | SettingSort::Secret, Value::String(s)) => {
                // Keys can be long.
                let most = if self.sort == SettingSort::Secret {
                    8000
                } else {
                    500
                };
                s.chars().count() <= most && !s.chars().any(char::is_control)
            }
            _ => false,
        }
    }
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Manifest> {
        let bad = |e: serde_json::Error| anyhow!("{BAD}: {e}");
        let text = text.trim_start_matches('\u{feff}');
        let value: Value = serde_json::from_str(text).map_err(bad)?;
        // Before the fields: a later format may have some that are unknown here.
        if value.get("api").and_then(Value::as_u64) > Some(API.into()) {
            bail!(NEWER);
        }
        let mut m: Manifest = serde_json::from_value(value).map_err(bad)?;
        for h in &mut m.hosts {
            *h = h.to_ascii_lowercase();
        }
        m.check().map_err(|e| anyhow!("{BAD}: {e}"))?;
        Ok(m)
    }

    fn check(&self) -> Result<()> {
        check_card(&self.id, &self.name, &self.home, &self.hosts)?;
        ensure!(self.api == API, "api: {API}");
        let parts: Vec<_> = self.version.split('.').collect();
        ensure!(
            parts.len() <= 3
                && parts
                    .iter()
                    .all(|p| (1..=6).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit())),
            "version: 1 to 3 numbers with dots between"
        );
        line("author", &self.author, 60)?;
        line("license", &self.license, 60)?;
        texts("about", &self.about, 300)?;
        ensure!(
            self.source.is_some() || !self.screens.is_empty(),
            "source or screens: at least one"
        );
        if let Some(s) = &self.source {
            let known = |k: &String| k != "program" && KINDS.contains(&k.as_str());
            ensure!(
                !s.kinds.is_empty() && s.kinds.iter().all(known),
                "source.kinds: video, picture, audio or document"
            );
        }
        ensure!(self.screens.len() <= 10, "screens: 10 at most");
        ensure!(self.settings.len() <= 20, "settings: 20 at most");
        names("screens.id", self.screens.iter().map(|s| &s.id))?;
        names("settings.id", self.settings.iter().map(|s| &s.id))?;
        for s in &self.screens {
            texts("screens.title", &s.title, 40)?;
        }
        for s in &self.settings {
            texts("settings.label", &s.label, 80)?;
            ensure!(
                (s.sort == SettingSort::Choice) != s.options.is_empty(),
                "settings.options: for a choice, and only there"
            );
            let options: HashSet<_> = s.options.iter().collect();
            ensure!(
                s.sort != SettingSort::Choice
                    || ((2..=50).contains(&s.options.len()) && options.len() == s.options.len()),
                "settings.options: 2 to 50, no two alike"
            );
            for o in &s.options {
                line("settings.options", o, 80)?;
            }
        }
        Ok(())
    }
}

/// Names for the code: in its addresses and objects they should need no quotes.
fn names<'a>(name: &str, all: impl Iterator<Item = &'a String>) -> Result<()> {
    let mut seen = HashSet::new();
    for s in all {
        let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_".contains(&b);
        ensure!(
            (1..=40).contains(&s.len()) && s.bytes().all(plain),
            "{name}: 1 to 40 of a-z, 0-9, - and _"
        );
        ensure!(seen.insert(s), "{name}: {s} is there twice");
    }
    Ok(())
}

fn line(name: &str, s: &str, most: usize) -> Result<()> {
    ensure!(
        !s.trim().is_empty() && s.chars().count() <= most && !s.chars().any(char::is_control),
        "{name}: 1 to {most} letters"
    );
    Ok(())
}

fn texts(name: &str, t: &Texts, most: usize) -> Result<()> {
    ensure!(t.contains_key("en"), "{name}: \"en\" is missing");
    t.values().try_for_each(|s| line(name, s, most))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn card() -> Value {
        json!({
            "id": "ornek-arsiv", "name": "Örnek Arşiv", "version": "1.0.0", "api": 1,
            "author": "Ayşe", "home": "https://ornek.org", "license": "MIT",
            "about": {"en": "Searches the Example archive.", "tr": "Örnek arşivinde arar."},
            "hosts": ["Ornek.org"], "source": {"kinds": ["document", "audio"]}
        })
    }

    fn with(change: impl FnOnce(&mut Value)) -> Result<Manifest> {
        let mut v = card();
        change(&mut v);
        Manifest::parse(&v.to_string())
    }

    #[test]
    fn a_card_is_read() {
        let m = with(|_| ()).unwrap();
        assert_eq!((m.id.as_str(), m.api), ("ornek-arsiv", 1));
        assert_eq!(m.hosts, ["ornek.org"]);
        assert_eq!(m.about["tr"], "Örnek arşivinde arar.");
        // As Windows' editor writes it.
        assert!(Manifest::parse(&format!("\u{feff}{}", card())).is_ok());
    }

    #[test]
    fn what_is_wrong_is_named() {
        type Change = Box<dyn FnOnce(&mut Value)>;
        let set = |at: &'static str, to: Value| -> Change { Box::new(move |v| v[at] = to) };
        let wrong: Vec<(&str, Change)> = vec![
            ("hots", set("hots", json!([]))),
            ("about", set("about", json!({"tr": "Arar."}))),
            ("hosts", set("hosts", json!(["localhost"]))),
            ("hosts", set("hosts", json!(["192.168.1.1"]))),
            (
                "hosts",
                set(
                    "hosts",
                    json!((0..11).map(|n| format!("a{n}.org")).collect::<Vec<_>>()),
                ),
            ),
            ("source.kinds", set("source", json!({"kinds": ["program"]}))),
            ("source.kinds", set("source", json!({"kinds": []}))),
            (
                "source",
                Box::new(|v| drop(v.as_object_mut().unwrap().remove("source"))),
            ),
            ("home", set("home", json!("http://ornek.org"))),
            ("version", set("version", json!("yeni"))),
            ("version", set("version", json!("1.2.3.4"))),
            ("author", set("author", json!("  "))),
            ("id", set("id", json!("Örnek"))),
            ("api", set("api", json!(0))),
        ];
        for (name, change) in wrong {
            let e = with(change).unwrap_err().to_string();
            assert!(e.starts_with(BAD) && e.contains(name), "{name}: {e}");
        }
        assert!(
            Manifest::parse("[1")
                .unwrap_err()
                .to_string()
                .starts_with(BAD)
        );
    }

    #[test]
    fn what_a_newer_adm_knows_is_told_apart() {
        let newer = |change: fn(&mut Value)| with(change).unwrap_err().to_string();
        // A later format may have fields that are unknown here.
        assert_eq!(
            newer(|v| {
                v["api"] = json!(2);
                v["later"] = json!(1)
            }),
            NEWER
        );
    }

    #[test]
    fn pages_and_settings_are_checked() {
        let page = |id: &str| json!({"id": id, "title": {"en": "New"}});
        let choice = |options: Value| json!([{"id": "dil", "type": "choice", "label": {"en": "Language"}, "options": options}]);
        let m = with(|v| {
            v["screens"] = json!([page("yeni"), page("eski_2")]);
            v["settings"] = choice(json!(["tr", "ug"]));
        })
        .unwrap();
        assert_eq!((m.screens.len(), m.settings[0].usual()), (2, json!("tr")));
        // Pages alone are enough.
        with(|v| {
            v["screens"] = json!([page("yeni")]);
            v.as_object_mut().unwrap().remove("source");
        })
        .unwrap();
        for bad in [
            json!([{"id": "yeni", "title": {"tr": "Yeni"}}]),
            json!([page("yeni"), page("yeni")]),
            json!([page("Yeni sayfa")]),
            json!([page("")]),
        ] {
            assert!(with(|v| v["screens"] = bad.clone()).is_err(), "{bad}");
        }
        for bad in [
            json!(["tr"]),
            json!(["tr", "tr"]),
            json!(["tr", ""]),
            json!([]),
        ] {
            assert!(
                with(|v| v["settings"] = choice(bad.clone())).is_err(),
                "{bad}"
            );
        }
        let text =
            json!([{"id": "a", "type": "text", "label": {"en": "A"}, "options": ["x", "y"]}]);
        assert!(with(|v| v["settings"] = text).is_err());
    }
}
