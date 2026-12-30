//! What the browser extension's drop and window ask for: the running downloads, whether an
//! address is in the list already, pause/resume/show in folder, and starting what was picked on
//! the page without asking a second time.
//!
//! The answers carry names and numbers only: no addresses, folders or cookies. Nothing here
//! removes a download or a file.

use super::capture::{BatchDecision, StartMode};
use super::{Core, jobs};
use crate::events::{BatchEntry, CoreEvent};
use crate::model::{DownloadItem, ItemKind, Queue, Schedule, Status, Timestamp};
use crate::settings::Settings;
use anyhow::{Result, anyhow};
use prism_engine::EngineError;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Duration;

/// What this app answers beyond the first protocol, told in the `hello` reply: the running
/// downloads and `known`; picks that start by themselves (`start`, `zip`); a video's `part`,
/// `subtitles` and `formatId: "audio"`; the page as one file (`freeze`); the site as a source of
/// Discover (`sources`).
pub(super) const FEATURES: [&str; 5] = ["downloads", "picked", "parts", "freeze", "sources"];

/// "Download at night": a queue of its own, made on first use. Its hours can be changed in the
/// Scheduler like any other queue's.
pub const NIGHT_QUEUE: &str = "night";
const NIGHT_START: &str = "01:00";
const NIGHT_STOP: &str = "07:00";

/// The most downloads the extension's window lists.
const LIST_MAX: usize = 12;
/// Longer addresses aren't taken from the browser.
const ADDRESS_MAX: usize = 4000;
/// The most addresses one `known` asks about.
const KNOWN_MAX: usize = 32;

/// `formatId: "audio"`: the page's own MP3 choice once it was read, else MP3 in general.
pub(super) fn audio_choice(format_id: &str, probe: Option<&Value>) -> Option<Value> {
    if format_id != "audio" {
        return None;
    }
    let from_page = probe
        .and_then(|p| p.get("choices"))
        .and_then(Value::as_array)
        .and_then(|c| {
            c.iter().find(|c| {
                jobs::choice_is_audio(c)
                    && c.get("audioFormat").and_then(Value::as_str) == Some("mp3")
            })
        })
        .cloned();
    from_page.or_else(|| {
        serde_json::to_value(prism_video::Choice {
            id: "a-mp3".into(),
            kind: prism_video::ChoiceKind::Audio,
            label: "Audio · MP3".into(),
            audio_format: Some(prism_video::AudioFormat::Mp3),
            ..Default::default()
        })
        .ok()
    })
}

/// `part: {start, end}` in seconds, when it is a real part of the video.
pub(super) fn part_of(msg: &Value, duration: Option<f64>) -> Option<prism_video::Section> {
    serde_json::from_value::<prism_video::Section>(msg.get("part")?.clone())
        .ok()?
        .part_of(duration)
}

/// Subtitle files beside the video, automatic captions too, in the languages of Settings › Video
/// and in the language the user reads: the extension's (`lang`), else the app's.
pub(super) fn subtitle_options(settings: &Settings, msg: &Value) -> Value {
    let mut langs: Vec<String> = settings
        .video
        .subtitle_langs
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let own = msg
        .get("lang")
        .and_then(Value::as_str)
        .filter(|l| (2..=8).contains(&l.len()) && l.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or(settings.general.language.trim());
    if !own.is_empty() && !langs.iter().any(|l| l == own || l == "all") {
        langs.insert(0, own.to_string());
    }
    json!({"writeSubtitles": true, "autoSubtitles": true, "subLangs": langs})
}

/// When the server turned this download away (HTTP 403, a bot check) before it sent anything: the
/// extension then lets the user's browser download the file.
fn refused_at(item: &DownloadItem) -> Option<Timestamp> {
    let error = item.error.as_deref()?;
    let refused = item.kind == ItemKind::Http
        && item.status == Status::Failed
        && item.downloaded == 0
        && [EngineError::Http { status: 403 }, EngineError::BrowserCheck]
            .iter()
            .any(|e| e.user_message() == error);
    refused.then_some(item.last_try_at).flatten()
}

impl Core {
    /// `start` of a `batch` or `video` message: `"now"` or `"night"`. `None` when it isn't there:
    /// the app's own window decides, as before.
    pub(super) fn asked_start(&self, msg: &Value) -> Option<Result<StartMode>> {
        match msg.get("start").and_then(Value::as_str)? {
            "night" => Some(self.night_queue().map(StartMode::Queue)),
            "now" => Some(Ok(if self.settings().downloads.auto_start {
                StartMode::Now
            } else {
                StartMode::Later
            })),
            _ => None,
        }
    }

    fn night_queue(&self) -> Result<String> {
        if !self.queues().iter().any(|q| q.id == NIGHT_QUEUE) {
            let position = self.queues().len() as i64;
            self.upsert_queue(Queue {
                id: NIGHT_QUEUE.into(),
                name: "Night".into(),
                max_concurrent: 3,
                position,
                schedule: Schedule {
                    enabled: true,
                    start_time: Some(NIGHT_START.into()),
                    stop_time: Some(NIGHT_STOP.into()),
                    ..Default::default()
                },
                ..Default::default()
            })?;
        }
        Ok(NIGHT_QUEUE.into())
    }

    /// Adds links picked in the browser, without the selection window. With `zip` they go into a
    /// folder named after the page, and are packed into one ZIP once all of them are there.
    pub(super) fn add_picked(
        &self,
        title: String,
        page_url: Option<String>,
        entries: Vec<BatchEntry>,
        mode: StartMode,
        zip: bool,
    ) -> Result<usize> {
        let batch = self.stage_batch(title, page_url, entries);
        let save_dir = zip.then(|| {
            let name = super::sanitize_name(&prism_video::template::sanitize_component(
                batch.title.trim(),
            ));
            let name = match name.as_str() {
                "" | "." | ".." => "ADM".to_string(),
                _ => name,
            };
            // Its own folder each time: the ZIP packs the folder, so nothing older may lie in it.
            let dir = self.resolve_save_dir(&self.settings(), "images");
            prism_video::media::unique_path(dir.join(name), |p| p.exists())
        });
        let items = self.confirm_batch(BatchDecision {
            id: batch.id,
            urls: batch.entries.iter().map(|e| e.url.clone()).collect(),
            save_dir: save_dir.clone(),
            mode,
            ..Default::default()
        })?;
        if items.is_empty() {
            return Err(anyhow!("nothing to download"));
        }
        if let Some(dir) = save_dir {
            let core = self.clone();
            let ids: Vec<String> = items.iter().map(|i| i.id.clone()).collect();
            let _rt = crate::rt::enter();
            tokio::spawn(async move { core.zip_when_done(ids, dir).await });
        }
        Ok(items.len())
    }

    /// Packs these downloads once none of them is still to come, as `<folder>.zip` beside their
    /// folder. One that failed or was taken off the list is left out (the ZIP then lists the
    /// files that came); the files themselves stay.
    async fn zip_when_done(self, ids: Vec<String>, dir: PathBuf) {
        loop {
            let left: Vec<DownloadItem> = ids.iter().filter_map(|id| self.item(id)).collect();
            if left
                .iter()
                .all(|i| i.trashed || matches!(i.status, Status::Completed | Status::Failed))
            {
                let paths: Vec<PathBuf> = left
                    .iter()
                    .filter(|i| !i.trashed && i.status == Status::Completed)
                    .map(|i| i.path())
                    .filter(|p| p.exists())
                    .collect();
                let whole = paths.len() == ids.len() && paths.iter().all(|p| p.starts_with(&dir));
                let paths = if whole { vec![dir] } else { paths };
                if !paths.is_empty()
                    && let Err(e) = self.media_start(crate::media::MediaRequest::Zip { paths })
                {
                    tracing::warn!("ZIP of the picked files: {e:#}");
                }
                return;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    /// One download as the extension shows it.
    fn brief(&self, item: &DownloadItem) -> Value {
        let s = self.summary(item);
        let mut out = json!({"exists": item.status == Status::Completed && item.path().exists()});
        for key in [
            "id",
            "fileName",
            "status",
            "percent",
            "downloaded",
            "size",
            "speed",
            "etaSeconds",
        ] {
            out[key] = s[key].clone();
        }
        if item.media.as_ref().is_some_and(|m| m.section.is_some()) {
            out["part"] = json!(true);
        }
        if let Some(at) = refused_at(item) {
            out["refusedAt"] = json!(at);
        }
        out
    }

    /// `downloads`: what runs, waits or is paused, running ones first, and the speed of all.
    pub(super) fn browser_downloads(&self) -> Value {
        let mut items: Vec<DownloadItem> = {
            let st = self.0.state.lock();
            st.items
                .values()
                .filter(|i| {
                    !i.trashed
                        && (i.status.is_active()
                            || matches!(i.status, Status::Queued | Status::Paused))
                })
                .cloned()
                .collect()
        };
        let place = |s: Status| match s {
            Status::Queued => 1,
            Status::Paused => 2,
            _ => 0,
        };
        items.sort_by_key(|i| (place(i.status), std::cmp::Reverse(i.added_at)));
        let total = items.len();
        let speed: u64 = items
            .iter()
            .filter(|i| i.status.is_active())
            .filter_map(|i| self.summary(i)["speed"].as_u64())
            .sum();
        items.truncate(LIST_MAX);
        let list: Vec<Value> = items.iter().map(|i| self.brief(i)).collect();
        json!({"ok": true, "total": total, "speed": speed, "downloads": list})
    }

    /// The site of a tab as a source of Discover: whether it is one, a look at it, and adding what
    /// was found. The browser names addresses only; what a source asks is decided here, and it is
    /// added by the name of a draft.
    pub(super) async fn browser_source(&self, ty: &str, msg: &Value) -> Result<Value> {
        let s = |k: &str| {
            let v = msg.get(k).and_then(Value::as_str).unwrap_or("").trim();
            if v.len() <= ADDRESS_MAX { v } else { "" }
        };
        let brief = |i: crate::hub::SourceInfo| json!({"name": i.name, "added": i.added, "browser": !i.browser.is_empty()});
        if ty == "sourceHas" {
            let has = self.hub_has(s("pageUrl")).map(brief);
            return Ok(json!({"ok": true, "source": has}));
        }
        if ty == "sourceAdd" {
            let info = self.hub_add_draft(s("draft"))?;
            return Ok(json!({"ok": true, "source": brief(info)}));
        }
        let link = s("link");
        let hint = crate::hub::Hint {
            address: s("pageUrl").into(),
            searches: msg["searches"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|a| a.len() <= ADDRESS_MAX)
                .take(5)
                .map(str::to_string)
                .collect(),
            link: (!link.is_empty()).then(|| link.to_string()),
            page_only: msg["pageOnly"].as_bool().unwrap_or(false),
        };
        if hint.address.is_empty() || (ty == "sourceTeach" && hint.link.is_none()) {
            return Err(anyhow!("missing address"));
        }
        let mut looked = serde_json::to_value(self.hub_look(&hint).await?)?;
        looked["ok"] = json!(true);
        Ok(looked)
    }

    /// `known`: the newest download of each address that is in the list, by address.
    pub(super) fn browser_known(&self, msg: &Value) -> Value {
        let mut known = serde_json::Map::new();
        for url in msg
            .get("urls")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .take(KNOWN_MAX)
        {
            if let Some(item) = self.already_listed(url).and_then(|id| self.item(&id)) {
                known.insert(url.to_string(), self.brief(&item));
            }
        }
        json!({"ok": true, "known": known})
    }

    /// `downloadAction`: `pause`, `resume` or `reveal` one download.
    pub(super) fn browser_action(&self, msg: &Value) -> Result<(), &'static str> {
        let id = msg
            .get("downloadId")
            .and_then(Value::as_str)
            .ok_or("missing downloadId")?
            .to_string();
        if self.item(&id).is_none() {
            return Err("this download isn't in the list any more");
        }
        match msg.get("action").and_then(Value::as_str) {
            Some("pause") => self.pause_items(&[id]),
            Some("resume") => self.start_items(&[id]),
            Some("reveal") => self.emit(CoreEvent::Reveal { id }),
            _ => return Err("\"action\" is \"pause\", \"resume\" or \"reveal\""),
        }
        Ok(())
    }
}
