//! The pages of an add-on. It says what is on them; the window draws that with ADM's own parts.

use std::collections::HashSet;

use anyhow::{Result, ensure};
use serde::Serialize;
use serde_json::{Value, json};

use super::works::{self, MAX_LINES, Reading, link, text};
use super::{FAILED, OFF};
use crate::hub::{Found, address, tidy, unmarked};
use crate::manager::Core;

/// Parts and the things in them, all together.
const MAX_PARTS: usize = 500;
/// The state of a page as text.
const MAX_STATE: usize = 64 * 1024;
const MAX_TEXT: usize = 2000;
const MAX_OPTIONS: usize = 100;
/// No page offers programs.
const KINDS: [&str; 4] = ["video", "picture", "audio", "document"];

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Part {
    Heading {
        text: String,
    },
    Text {
        text: String,
    },
    /// Its words go into the state under `id`, and `state` with them ("page 1 again").
    Search {
        id: String,
        label: String,
        state: Value,
    },
    /// The same with the id of an option.
    Choice {
        id: String,
        label: String,
        options: Vec<Choice>,
        state: Value,
    },
    /// Lays `state` over the state of the page.
    Button {
        label: String,
        state: Value,
    },
    List {
        items: Vec<Item>,
    },
    Grid {
        items: Vec<Item>,
    },
    Link {
        text: String,
        url: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Choice {
    pub id: String,
    pub label: String,
}

/// A thing in a list or a grid: a work of Discover's, or a way to another state of the page.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "is", rename_all = "camelCase")]
pub enum Item {
    Work {
        work: Box<Found>,
    },
    Way {
        title: String,
        note: String,
        thumb: String,
        state: Value,
    },
}

impl Core {
    /// What is on a page of an add-on in this state. A newer call ends the older one.
    pub async fn addon_screen(&self, id: &str, screen: &str, state: Value) -> Result<Vec<Part>> {
        let info = self.addons().into_iter().find(|a| a.id == id && a.on);
        let info = info.filter(|a| a.screens.iter().any(|s| s.id == screen));
        let info = info.ok_or_else(|| anyhow::anyhow!(OFF))?;
        ensure!(
            state.is_object() && state.to_string().len() <= MAX_STATE,
            "{FAILED}: the state of a page has 64 KB at most"
        );
        let args = vec![json!(screen), json!({ "state": state })];
        let answer = self.addon_call(id, "screen", args, true).await?;
        let of = Reading {
            id,
            hosts: &info.hosts,
            kinds: &KINDS,
            kind: None,
        };
        Ok(parts(&of, &answer, &mut |line| self.addon_note(id, line)))
    }
}

/// Cut where it is too long.
fn cut(s: &str, most: usize) -> String {
    s.chars().take(most).collect()
}

/// A text of several lines, without anything else that isn't a letter.
fn lines(s: &str) -> String {
    let clean = s.lines().map(unmarked).collect::<Vec<_>>().join("\n");
    clean.trim().to_string()
}

pub(super) fn parts(of: &Reading, answer: &Value, log: works::Log) -> Vec<Part> {
    let mut said = 0;
    let mut say = |text: String| {
        said += 1;
        if said <= MAX_LINES {
            log(text);
        }
    };
    let Some(given) = answer.get("parts").and_then(Value::as_array) else {
        say("the answer has no list `parts`".into());
        return Vec::new();
    };
    let mut left = MAX_PARTS;
    let mut all = Vec::new();
    for (n, v) in given.iter().enumerate().map(|(i, v)| (i + 1, v)) {
        if left == 0 {
            say(format!(
                "only the first {MAX_PARTS} parts and items are taken"
            ));
            break;
        }
        left -= 1;
        match part(of, v, &mut left, &mut |l| say(format!("part {n}, {l}"))) {
            Ok(p) => all.push(p),
            Err(wrong) => say(format!("part {n}: {wrong}")),
        }
    }
    all
}

fn part(of: &Reading, v: &Value, left: &mut usize, log: works::Log) -> Result<Part, String> {
    let some = |name: &str| {
        Some(tidy(&text(v, name)))
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("no {name}"))
    };
    let own_id = || {
        Some(text(v, "id"))
            .filter(|s| (1..=100).contains(&s.chars().count()))
            .ok_or_else(|| "no id".to_string())
    };
    Ok(match text(v, "type").as_str() {
        "heading" => Part::Heading {
            text: some("text")?,
        },
        "text" => {
            let all = lines(&text(v, "text"));
            if all.is_empty() {
                return Err("no text".into());
            }
            let shown = cut(&all, MAX_TEXT);
            if shown.len() < all.len() {
                log(format!("only its first {MAX_TEXT} letters are shown"));
            }
            Part::Text { text: shown }
        }
        "search" => Part::Search {
            id: own_id()?,
            label: tidy(&text(v, "label")),
            state: state_of(v).unwrap_or_else(|| json!({})),
        },
        "choice" => {
            let given = v.get("options").and_then(Value::as_array);
            let given = given.map(Vec::as_slice).unwrap_or_default();
            let mut seen = HashSet::new();
            let one = |o: &Value| {
                let plain = json!({ "label": o });
                let label = tidy(&text(if o.is_object() { o } else { &plain }, "label"));
                let id = if o.is_object() {
                    text(o, "id")
                } else {
                    text(&plain, "label")
                };
                (!label.is_empty() && !id.is_empty()).then_some(Choice { id, label })
            };
            let options: Vec<Choice> = given
                .iter()
                .filter_map(one)
                .filter(|o| seen.insert(o.id.clone()))
                .take(MAX_OPTIONS)
                .collect();
            if options.is_empty() {
                return Err("no options".into());
            }
            Part::Choice {
                id: own_id()?,
                label: tidy(&text(v, "label")),
                options,
                state: state_of(v).unwrap_or_else(|| json!({})),
            }
        }
        "button" => Part::Button {
            label: some("label")?,
            state: state_of(v).ok_or("no state")?,
        },
        "link" => {
            let url = address(&link(v, "url"));
            if url.is_empty() {
                return Err("not an open https address".into());
            }
            Part::Link {
                text: some("text")?,
                url,
            }
        }
        "list" => Part::List {
            items: items(of, v, left, log),
        },
        "grid" => Part::Grid {
            items: items(of, v, left, log),
        },
        "" => return Err("no type".into()),
        other => return Err(format!("no such type: {}", cut(other, 40))),
    })
}

fn state_of(v: &Value) -> Option<Value> {
    v.get("state")
        .filter(|s| s.is_object() && s.to_string().len() <= MAX_STATE)
        .cloned()
}

fn items(of: &Reading, v: &Value, left: &mut usize, log: works::Log) -> Vec<Item> {
    let given = v.get("items").and_then(Value::as_array);
    if given.is_none() {
        log("no list `items`".into());
    }
    let given = given.map(Vec::as_slice).unwrap_or_default();
    let mut seen = HashSet::new();
    let mut all = Vec::new();
    for (n, v) in given.iter().enumerate().map(|(i, v)| (i + 1, v)) {
        if *left == 0 {
            log(format!(
                "only the first {MAX_PARTS} parts and items are taken"
            ));
            break;
        }
        *left -= 1;
        if let Some(state) = state_of(v) {
            let title = tidy(&text(v, "title"));
            if title.is_empty() {
                log(format!("item {n}: no title"));
                continue;
            }
            let thumb = link(v, "thumb");
            all.push(Item::Way {
                title,
                note: tidy(&text(v, "note")),
                thumb: if works::own_picture(&thumb, of.hosts) {
                    thumb
                } else {
                    String::new()
                },
                state,
            });
            continue;
        }
        match works::work(of, v, &mut |l| log(format!("item {n}, {l}"))) {
            Ok(w) if !seen.insert(w.id.clone()) => {
                log(format!("item {n}: its id was there before"));
            }
            Ok(w) => all.push(Item::Work { work: Box::new(w) }),
            Err(wrong) => log(format!("item {n}: {wrong}")),
        }
    }
    all
}
