//! Followed channels and playlists: looked at now and then, and what is new is downloaded.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Result, anyhow};
use prism_video::PlaylistEntry;
use serde::{Deserialize, Serialize};

use crate::events::CoreEvent;
use crate::manager::{Core, StartMode, VideoDecision, VideoEntry};
use crate::model::{Timestamp, now_ms};

/// How often a channel is looked at.
const EVERY_MS: i64 = 60 * 60 * 1000;
/// Videos read from the top of the list each time.
const LOOK_AT: usize = 30;
/// Ids remembered per channel, so a video isn't taken twice.
const REMEMBER: usize = 400;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Follow {
    pub id: String,
    pub url: String,
    pub title: String,
    pub thumbnail: Option<String>,
    /// The quality for its videos (a `Choice` of the video window's playlist list).
    pub choice: serde_json::Value,
    pub save_dir: Option<PathBuf>,
    pub paused: bool,
    pub added_at: Timestamp,
    pub checked_at: Option<Timestamp>,
    /// When something new last came, how many so far, and its title.
    pub last_new_at: Option<Timestamp>,
    pub taken: u32,
    pub last_title: Option<String>,
    pub error: Option<String>,
    /// Seen already (newest first).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub known: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FollowRequest {
    pub url: String,
    pub choice: serde_json::Value,
    pub save_dir: Option<PathBuf>,
    /// Also download this many of the videos already there.
    pub latest: usize,
}

fn key(e: &PlaylistEntry) -> String {
    e.id.clone().unwrap_or_else(|| e.url.clone())
}

/// What came since the last look, oldest first. A channel lists its newest videos first, so
/// everything after the first one already seen is older: when a video is deleted, an old one
/// moves up into the part that is read, and it isn't new. A playlist can grow at either end.
fn new_entries(known: &[String], entries: &[PlaylistEntry], channel: bool) -> Vec<PlaylistEntry> {
    let mut new: Vec<PlaylistEntry> = Vec::new();
    for e in entries {
        if known.contains(&key(e)) {
            if channel {
                break;
            }
            continue;
        }
        // Not finished yet: it is new once it is.
        if !e.live {
            new.push(e.clone());
        }
    }
    new.reverse();
    new
}

/// Whether the address is a list somebody puts together, not a channel's own.
fn is_playlist(url: &str) -> bool {
    url.contains("list=") || url.contains("/playlist") || url.contains("/sets/")
}

/// `Blender - Videos` → `Blender`.
fn channel_name(title: &str) -> String {
    ["- Videos", "- Shorts", "- Live"]
        .iter()
        .find_map(|t| title.strip_suffix(t))
        .unwrap_or(title)
        .trim()
        .to_string()
}

impl Core {
    pub fn follows(&self) -> Vec<Follow> {
        self.0.follows.lock().clone()
    }

    pub(crate) fn load_follows(&self) {
        let rows = self.0.db.follows().unwrap_or_default();
        *self.0.follows.lock() = rows
            .iter()
            .filter_map(|r| serde_json::from_str(r).ok())
            .collect();
    }

    fn follows_changed(&self) {
        // The ids only matter here.
        let list = self
            .follows()
            .into_iter()
            .map(|f| Follow {
                known: Vec::new(),
                ..f
            })
            .collect();
        self.emit(CoreEvent::FollowsChanged(list));
    }

    /// Changes one followed channel and keeps it. `None`: it isn't followed any more.
    fn with_follow(&self, id: &str, f: impl FnOnce(&mut Follow)) -> Option<Follow> {
        let changed = {
            let mut list = self.0.follows.lock();
            let one = list.iter_mut().find(|x| x.id == id)?;
            f(one);
            one.clone()
        };
        if let Ok(data) = serde_json::to_string(&changed)
            && let Err(e) = self.0.db.upsert_follow(id, &data)
        {
            tracing::warn!("saving a followed channel: {e}");
        }
        self.follows_changed();
        Some(changed)
    }

    async fn newest_of(&self, url: &str) -> Result<prism_video::PlaylistInfo> {
        crate::manager::prepare_probe_tools(self).await?;
        let limit = if is_playlist(url) { REMEMBER } else { LOOK_AT };
        self.0
            .video
            .latest(url, limit)
            .await
            .map_err(|e| anyhow!("{e}"))
    }

    /// Follows a channel or playlist. What is there already is not downloaded, except the
    /// `latest` ones asked for.
    pub async fn follow(&self, r: FollowRequest) -> Result<Follow> {
        let url = r.url.trim().to_string();
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err(anyhow!("this is not a web address"));
        }
        // A quality that can't be read would quietly become the best one, hour after hour.
        serde_json::from_value::<prism_video::Choice>(r.choice.clone())
            .map_err(|e| anyhow!("the picked quality is not valid: {e}"))?;
        let url = prism_video::probe::channel_videos(&url).unwrap_or(url);
        if self.0.follows.lock().iter().any(|f| f.url == url) {
            return Err(anyhow!("this channel is already followed"));
        }
        let list = self.newest_of(&url).await?;
        let mut known: Vec<String> = list.entries.iter().filter(|e| !e.live).map(key).collect();
        // The ones asked for are taken as new by the first look below.
        let wanted: Vec<String> = known.iter().take(r.latest).cloned().collect();
        let now = now_ms();
        let f = Follow {
            id: uuid::Uuid::new_v4().simple().to_string(),
            title: list
                .uploader
                .clone()
                .filter(|_| !is_playlist(&url))
                .or(list.title.as_deref().map(channel_name))
                .unwrap_or_else(|| url.clone()),
            thumbnail: list.entries.first().and_then(|e| e.thumbnail.clone()),
            url,
            choice: r.choice,
            save_dir: r.save_dir.filter(|p| !p.as_os_str().is_empty()),
            added_at: now,
            checked_at: Some(now),
            ..Default::default()
        };
        self.0.follows.lock().push(f.clone());
        let first: Vec<PlaylistEntry> = list
            .entries
            .iter()
            .filter(|e| wanted.contains(&key(e)))
            .rev()
            .cloned()
            .collect();
        known.truncate(REMEMBER);
        self.with_follow(&f.id, |x| x.known = known);
        self.take(&f.id, &first)?;
        self.follows()
            .into_iter()
            .find(|x| x.id == f.id)
            .ok_or_else(|| anyhow!("stopped following"))
    }

    pub fn unfollow(&self, id: &str) -> Result<()> {
        self.0.follows.lock().retain(|f| f.id != id);
        self.0.db.delete_follow(id)?;
        self.follows_changed();
        Ok(())
    }

    pub fn pause_follow(&self, id: &str, paused: bool) {
        self.with_follow(id, |f| f.paused = paused);
    }

    /// Adds the videos to the list and starts them.
    fn take(&self, id: &str, entries: &[PlaylistEntry]) -> Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        let Some(f) = self.follows().into_iter().find(|f| f.id == id) else {
            return Ok(());
        };
        self.confirm_video(VideoDecision {
            page_url: f.url.clone(),
            choice: f.choice.clone(),
            options: serde_json::json!({}),
            save_dir: f.save_dir.clone(),
            title: Some(f.title.clone()),
            entries: entries
                .iter()
                .map(|e| VideoEntry {
                    url: e.url.clone(),
                    title: e.title.clone(),
                    index: None,
                })
                .collect(),
            mode: StartMode::Now,
            one_at_a_time: entries.len() > 1,
            ..Default::default()
        })?;
        self.with_follow(id, |f| {
            f.taken += entries.len() as u32;
            f.last_new_at = Some(now_ms());
            f.last_title = entries.last().and_then(|e| e.title.clone());
        });
        Ok(())
    }

    /// Looks at a channel now; returns how many videos were new.
    pub async fn check_follow(&self, id: &str) -> Result<usize> {
        let Some(f) = self.follows().into_iter().find(|f| f.id == id) else {
            return Ok(0);
        };
        // One look at a time: a second one would take the same videos again.
        let _one = self.0.follow_check.lock().await;
        let list = self.newest_of(&f.url).await;
        let list = match list {
            Ok(l) => l,
            Err(e) => {
                let text = format!("{e:#}");
                self.with_follow(id, |f| {
                    f.checked_at = Some(now_ms());
                    f.error = Some(text);
                });
                return Err(e);
            }
        };
        let mut new = Vec::new();
        self.with_follow(id, |f| {
            new = new_entries(&f.known, &list.entries, !is_playlist(&f.url));
            // Remembered before they're added: a crash in between leaves one out rather than
            // downloading everything again.
            let mut known: Vec<String> = new.iter().rev().map(key).collect();
            known.append(&mut f.known);
            known.truncate(REMEMBER);
            f.known = known;
            f.checked_at = Some(now_ms());
            f.error = None;
        });
        self.take(id, &new)?;
        Ok(new.len())
    }

    /// Looks at the channels whose turn it is, all day long.
    pub(crate) async fn follow_loop(self) {
        // Let the app start first.
        tokio::time::sleep(Duration::from_secs(20)).await;
        loop {
            let now = now_ms();
            let due = self.follows().into_iter().find(|f| {
                // A clock set back leaves a time in the future: that counts as due, too.
                !f.paused
                    && f.checked_at
                        .is_none_or(|t| now - t >= EVERY_MS || t > now + EVERY_MS)
            });
            if let Some(f) = due
                && let Err(e) = self.check_follow(&f.id).await
            {
                tracing::warn!("looking at {}: {e:#}", f.url);
            }
            tokio::time::sleep(Duration::from_secs(15)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str) -> PlaylistEntry {
        PlaylistEntry {
            id: Some(id.into()),
            url: format!("https://v/{id}"),
            ..Default::default()
        }
    }

    fn ids(v: &[PlaylistEntry]) -> Vec<&str> {
        v.iter().filter_map(|e| e.id.as_deref()).collect()
    }

    #[test]
    fn only_what_is_newer_counts_as_new() {
        let known: Vec<String> = ["c", "b", "a"].map(String::from).to_vec();
        let list = |s: &[&str]| s.iter().map(|i| entry(i)).collect::<Vec<_>>();
        assert_eq!(
            ids(&new_entries(&known, &list(&["e", "d", "c", "b"]), true)),
            ["d", "e"]
        );
        assert!(new_entries(&known, &list(&["c", "b", "a"]), true).is_empty());
        // "c" was deleted, so an old video nobody saw yet came into view.
        assert!(new_entries(&known, &list(&["b", "a", "old"]), true).is_empty());
        // A playlist somebody adds to at the end.
        assert_eq!(
            ids(&new_entries(&known, &list(&["a", "b", "c", "d"]), false)),
            ["d"]
        );
    }

    #[test]
    fn a_stream_is_new_once_it_is_over() {
        let known = vec!["a".to_string()];
        let mut on_air = entry("s");
        on_air.live = true;
        assert!(new_entries(&known, &[on_air.clone(), entry("a")], true).is_empty());
        on_air.live = false;
        assert_eq!(
            ids(&new_entries(&known, &[on_air, entry("a")], true)),
            ["s"]
        );
    }

    #[test]
    fn names_and_kinds_of_lists() {
        assert_eq!(channel_name("Blender - Videos"), "Blender");
        assert_eq!(channel_name("My - Videos list"), "My - Videos list");
        assert!(is_playlist("https://www.youtube.com/playlist?list=PL1"));
        assert!(!is_playlist("https://www.youtube.com/@Blender/videos"));
    }
}
