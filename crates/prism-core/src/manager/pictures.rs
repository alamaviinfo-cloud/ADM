//! Pictures picked from a post, album, board or profile (see `prism_video::gallery`).

use std::path::PathBuf;

use anyhow::{Result, anyhow};
use prism_video::{GalleryInfo, Probe, RequestContext, Tool, ToolProgress, gallery};
use serde::Deserialize;

use super::Core;
use super::capture::{NewItem, StartMode};
use crate::events::CoreEvent;
use crate::model::{DownloadItem, Status};

/// What the picture window picked.
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct PicturesDecision {
    pub capture_id: String,
    pub page_url: String,
    pub title: Option<String>,
    pub entries: Vec<PictureEntry>,
    pub save_dir: Option<PathBuf>,
    /// In a folder of their own, named after the post or profile.
    pub own_folder: bool,
    pub mode: StartMode,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct PictureEntry {
    pub url: String,
    pub file_name: String,
    pub video: bool,
}

/// The pictures of a page, when it is one of pictures. `None`: read it as a video page.
pub(super) async fn of_page(core: &Core, url: &str, ctx: &RequestContext) -> Result<Option<Probe>> {
    if gallery::is_picture_page(url) {
        return read(core, url, ctx).await.map(|g| Some(Probe::Gallery(g)));
    }
    if gallery::is_instagram_post(url) {
        return match core.0.video.instagram_pictures(url, ctx).await {
            Ok(g) => Ok(g.map(Probe::Gallery)),
            // The video reader says what's wrong, with its own second tries.
            Err(e) => {
                tracing::debug!("no pictures read from an Instagram post: {e}");
                Ok(None)
            }
        };
    }
    Ok(None)
}

/// A post in which no video was found: its pictures, if it has any.
pub(super) async fn instead_of_video(
    core: &Core,
    url: &str,
    ctx: &RequestContext,
    err: &prism_video::VideoError,
) -> Option<Probe> {
    if !gallery::may_have_pictures(url) || !gallery::has_no_video(err) {
        return None;
    }
    match read(core, url, ctx).await {
        Ok(g) => Some(Probe::Gallery(g)),
        Err(e) => {
            tracing::warn!("no pictures either: {e:#}");
            None
        }
    }
}

async fn read(core: &Core, url: &str, ctx: &RequestContext) -> Result<GalleryInfo> {
    core.0
        .video
        .pictures(url, ctx, tools_progress(core))
        .await
        .map_err(|e| anyhow!("{e}"))
}

/// Tells the open window which tool is being installed.
pub(crate) fn tools_progress(core: &Core) -> impl Fn(ToolProgress) + Send + Sync + 'static {
    let core = core.clone();
    move |p: ToolProgress| {
        core.emit(CoreEvent::ToolsProgress {
            tool: match p.tool {
                Tool::Uv | Tool::GalleryDl => "gallerydl".into(),
                t => format!("{t:?}").to_lowercase(),
            },
            downloaded: p.downloaded,
            total: p.total,
        })
    }
}

/// At most 60 letters of a post's text, ending with a whole word.
fn short_title(title: &str) -> String {
    let title = title.trim();
    let short: String = title.chars().take(60).collect();
    if short.len() == title.len() {
        return short;
    }
    match short.rsplit_once(char::is_whitespace) {
        Some((words, _)) if words.chars().count() > 20 => words.trim_end().to_string(),
        _ => short,
    }
}

/// Whether two downloads were picked together from one post.
fn same_post(a: &DownloadItem, b: &DownloadItem) -> bool {
    a.referer.is_some()
        && a.referer == b.referer
        && a.save_dir == b.save_dir
        && a.kind == b.kind
        && (a.added_at - b.added_at).abs() < 10_000
}

impl Core {
    /// For a file picked together with others from one post: whether it was the last to finish.
    /// `None`: it came alone.
    pub fn last_of_post(&self, item: &DownloadItem) -> Option<bool> {
        let st = self.0.state.lock();
        let mut others = st
            .items
            .values()
            .filter(|i| i.id != item.id && same_post(i, item))
            .peekable();
        others.peek()?;
        Some(others.all(|i| matches!(i.status, Status::Completed | Status::Failed)))
    }

    /// Downloads the picked pictures.
    pub fn confirm_pictures(&self, d: PicturesDecision) -> Result<Vec<DownloadItem>> {
        if !d.capture_id.is_empty() {
            self.0.state.lock().videos.remove(&d.capture_id);
        }
        let settings = self.settings();
        let folder = d
            .title
            .as_deref()
            .filter(|_| d.own_folder)
            .map(|t| {
                super::sanitize_name(&prism_video::template::sanitize_component(&short_title(t)))
            })
            .filter(|n| !n.is_empty() && n != "." && n != "..");
        let items = d
            .entries
            .iter()
            .filter(|e| e.url.starts_with("https://") || e.url.starts_with("http://"))
            .map(|e| {
                let category = if e.video { "video" } else { "images" };
                let dir = d
                    .save_dir
                    .clone()
                    .filter(|p| !p.as_os_str().is_empty())
                    // Clips stay with the pictures they were posted with.
                    .unwrap_or_else(|| self.resolve_save_dir(&settings, "images"));
                NewItem {
                    url: e.url.clone(),
                    file_name: Some(super::sanitize_name(
                        &prism_video::template::sanitize_component(&e.file_name),
                    )),
                    category: Some(category.into()),
                    save_dir: Some(match &folder {
                        Some(f) => dir.join(f),
                        None => dir,
                    }),
                    // Some sites (Pixiv) only hand out a picture to their own pages.
                    referer: Some(d.page_url.clone()),
                    ..Default::default()
                }
            })
            .collect();
        self.add_items(items, d.mode)
    }
}

#[cfg(test)]
mod tests {
    use super::short_title;

    #[test]
    fn folder_names_end_with_a_whole_word() {
        assert_eq!(short_title(" Spring "), "Spring");
        assert_eq!(
            short_title("I love @spacecenterhou! Some of the best Spaceflight hardware on display"),
            "I love @spacecenterhou! Some of the best Spaceflight"
        );
        // Languages written without spaces are cut at the length.
        assert_eq!(short_title(&"春".repeat(90)).chars().count(), 60);
    }
}
