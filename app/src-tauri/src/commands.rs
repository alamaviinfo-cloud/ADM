//! `invoke` commands exposed to the UI. Thin wrappers over `prism_core::Core`.

use crate::windows;
use prism_core::events::{BatchInfo, CaptureInfo, CaptureSource, VideoCapture};
use prism_core::grabber::GrabberConfig;
use prism_core::hub::topics;
use prism_core::manager::{
    BatchDecision, Bootstrap, CaptureDecision, Core, ItemDetails, ItemPatch, NewItem, StartMode,
    VideoDecision,
};
use prism_core::model::*;
use prism_core::settings::Settings;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_opener::OpenerExt;

pub(crate) type CmdResult<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[tauri::command]
pub async fn bootstrap(core: State<'_, Core>) -> CmdResult<Bootstrap> {
    Ok(core.bootstrap())
}

#[tauri::command]
pub async fn update_settings(
    core: State<'_, Core>,
    app: AppHandle,
    patch: serde_json::Value,
) -> CmdResult<Settings> {
    let settings = core.update_settings(&patch).map_err(err)?;
    crate::apply_shell_settings(&app, &settings);
    Ok(settings)
}

#[tauri::command]
pub async fn toggle_speed_limiter(core: State<'_, Core>, app: AppHandle) -> CmdResult<bool> {
    let on = core.toggle_speed_limiter().map_err(err)?;
    crate::tray::refresh(&app);
    Ok(on)
}

// ----- adding downloads ---------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddUrlArgs {
    url: String,
    referer: Option<String>,
    username: Option<String>,
    password: Option<String>,
    file_name: Option<String>,
}

/// Open the "Download File" dialog for a URL typed or pasted by the user.
/// "Freeze the page": the page at this address as one HTML file.
#[tauri::command]
pub async fn freeze_page(core: State<'_, Core>, url: String) -> CmdResult<DownloadItem> {
    let req = prism_core::manager::pages::PageRequest {
        url,
        ..Default::default()
    };
    core.freeze_page(req).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn add_url(core: State<'_, Core>, args: AddUrlArgs) -> CmdResult<CaptureInfo> {
    let url = args.url.trim().to_string();
    if url.is_empty() {
        return Err("Enter an address".into());
    }
    if !(url.contains("://") || url.starts_with("magnet:")) {
        return Err("The address must start with http://, https://, ftp:// or magnet:".into());
    }
    let n = NewItem {
        url,
        referer: args.referer,
        username: args.username.filter(|u| !u.is_empty()),
        password: args.password,
        file_name: args.file_name.filter(|f| !f.is_empty()),
        ..Default::default()
    };
    Ok(core.capture(n, CaptureSource::Manual))
}

#[tauri::command]
pub async fn get_capture(core: State<'_, Core>, id: String) -> CmdResult<Option<CaptureInfo>> {
    Ok(core.pending_capture(&id))
}

#[tauri::command]
pub async fn confirm_capture(
    core: State<'_, Core>,
    decision: CaptureDecision,
) -> CmdResult<DownloadItem> {
    core.confirm_capture(decision).map_err(err)
}

#[tauri::command]
pub async fn cancel_capture(core: State<'_, Core>, id: String) -> CmdResult<()> {
    core.cancel_capture(&id);
    Ok(())
}

#[tauri::command]
pub async fn reprobe_capture(
    core: State<'_, Core>,
    id: String,
    username: Option<String>,
    password: Option<String>,
) -> CmdResult<()> {
    core.reprobe_capture(&id, username, password);
    Ok(())
}

#[tauri::command]
pub async fn batch_from_pattern(core: State<'_, Core>, pattern: String) -> CmdResult<BatchInfo> {
    core.batch_from_pattern(&pattern).map_err(err)
}

/// Batch from pasted text / a text file: every URL found becomes an entry.
#[tauri::command]
pub async fn batch_from_text(core: State<'_, Core>, text: String) -> CmdResult<BatchInfo> {
    let entries: Vec<prism_core::events::BatchEntry> = text
        .split_whitespace()
        .filter(|t| t.contains("://") || t.starts_with("magnet:"))
        .map(|u| prism_core::events::BatchEntry {
            url: u.to_string(),
            ..Default::default()
        })
        .collect();
    if entries.is_empty() {
        return Err("No addresses found".into());
    }
    Ok(core.open_batch("Links from text".into(), None, entries))
}

#[tauri::command]
pub async fn get_batch(core: State<'_, Core>, id: String) -> CmdResult<Option<BatchInfo>> {
    Ok(core.pending_batch(&id))
}

/// The size of one link in the batch window (`None`: the server doesn't tell).
#[tauri::command]
pub async fn batch_link_size(
    core: State<'_, Core>,
    id: String,
    url: String,
) -> CmdResult<Option<u64>> {
    Ok(core.batch_link_size(&id, &url).await)
}

#[tauri::command]
pub async fn confirm_batch(core: State<'_, Core>, decision: BatchDecision) -> CmdResult<usize> {
    core.confirm_batch(decision).map(|v| v.len()).map_err(err)
}

#[tauri::command]
pub async fn cancel_batch(core: State<'_, Core>, id: String) -> CmdResult<()> {
    core.cancel_batch(&id);
    Ok(())
}

#[tauri::command]
pub async fn get_video(core: State<'_, Core>, id: String) -> CmdResult<Option<VideoCapture>> {
    Ok(core.pending_video(&id))
}

/// Open the video quality picker for a page URL typed by the user.
#[tauri::command]
pub async fn open_video_url(core: State<'_, Core>, url: String) -> CmdResult<VideoCapture> {
    Ok(core.open_video(url, None, Vec::new(), None))
}

#[tauri::command]
pub async fn probe_video(core: State<'_, Core>, url: String) -> CmdResult<serde_json::Value> {
    // The browser tab's session when the window came from its in-page button.
    core.probe_video_for_window(&url)
        .await
        .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn confirm_video(core: State<'_, Core>, decision: VideoDecision) -> CmdResult<usize> {
    core.confirm_video(decision).map(|v| v.len()).map_err(err)
}

/// The pictures picked from a post, album or profile.
#[tauri::command]
pub async fn confirm_pictures(
    core: State<'_, Core>,
    decision: prism_core::manager::pictures::PicturesDecision,
) -> CmdResult<usize> {
    core.confirm_pictures(decision)
        .map(|v| v.len())
        .map_err(err)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleArgs {
    pub url: String,
    pub file_name: String,
    pub referer: Option<String>,
    pub save_dir: Option<String>,
}

/// A video's subtitles on their own (#435): a small download into the folder for videos.
#[tauri::command]
pub async fn add_subtitles(core: State<'_, Core>, args: SubtitleArgs) -> CmdResult<usize> {
    if !(args.url.starts_with("https://") || args.url.starts_with("http://")) {
        return Err("The address must start with http://, https://, ftp:// or magnet:".into());
    }
    let n = NewItem {
        url: args.url,
        kind: Some(ItemKind::Http),
        file_name: Some(args.file_name),
        save_dir: args
            .save_dir
            .filter(|d| !d.trim().is_empty())
            .map(PathBuf::from),
        category: Some("video".into()),
        referer: args.referer,
        ..Default::default()
    };
    core.add_items(vec![n], StartMode::Now)
        .map(|v| v.len())
        .map_err(err)
}

// ----- search inside videos -------------------------------------------------------------------

#[tauri::command]
pub async fn speech_status(
    core: State<'_, Core>,
) -> CmdResult<prism_core::transcripts::SpeechStatus> {
    Ok(core.speech_status())
}

#[tauri::command]
pub fn speech_jobs(core: State<'_, Core>) -> Vec<prism_core::transcripts::SpeechJob> {
    core.speech_jobs()
}

/// Listens to files; returns how many were taken (others can't have speech).
#[tauri::command]
pub async fn make_searchable(core: State<'_, Core>, paths: Vec<PathBuf>) -> CmdResult<usize> {
    Ok(core.make_searchable(paths))
}

#[tauri::command]
pub fn speech_cancel(core: State<'_, Core>, path: PathBuf) {
    core.speech_cancel(&path);
}

#[tauri::command]
pub async fn unsearched_files(core: State<'_, Core>) -> CmdResult<Vec<PathBuf>> {
    Ok(core.unsearched_files())
}

#[tauri::command]
pub async fn searchable_files(
    core: State<'_, Core>,
) -> CmdResult<Vec<prism_core::transcripts::SearchableFile>> {
    core.searchable_files().map_err(err)
}

#[tauri::command]
pub async fn spoken_lines(core: State<'_, Core>, id: String) -> CmdResult<serde_json::Value> {
    let lines = core.spoken_lines(&id).map_err(err)?;
    serde_json::to_value(lines).map_err(err)
}

#[tauri::command]
pub async fn search_spoken(
    core: State<'_, Core>,
    query: String,
) -> CmdResult<Vec<prism_core::transcripts::SpokenHit>> {
    core.search_spoken(&query).map_err(err)
}

#[tauri::command]
pub async fn forget_transcript(core: State<'_, Core>, id: String) -> CmdResult<()> {
    core.forget_transcript(&id).map_err(err)
}

#[tauri::command]
pub async fn save_subtitles(core: State<'_, Core>, id: String) -> CmdResult<PathBuf> {
    core.save_subtitles(&id).map_err(err)
}

#[tauri::command]
pub async fn save_spoken_clip(
    core: State<'_, Core>,
    id: String,
    start: f64,
    end: f64,
) -> CmdResult<PathBuf> {
    core.save_spoken_clip(&id, start, end).await.map_err(err)
}

/// The path of a searchable file, which the window's player may read from now on. Only files
/// of that list are ever opened up to a page.
#[tauri::command]
pub async fn spoken_media(app: AppHandle, core: State<'_, Core>, id: String) -> CmdResult<PathBuf> {
    let path = core.searchable_path(&id).map_err(err)?;
    app.asset_protocol_scope().allow_file(&path).map_err(err)?;
    Ok(path)
}

// ----- from your phone ------------------------------------------------------------------------

#[tauri::command]
pub async fn phone(core: State<'_, Core>) -> CmdResult<prism_core::phone::PhoneState> {
    Ok(core.phone())
}

#[tauri::command]
pub async fn set_phone(
    core: State<'_, Core>,
    setup: prism_core::phone::PhoneSetup,
) -> CmdResult<prism_core::phone::PhoneState> {
    core.set_phone(setup).map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn clear_phone_links(core: State<'_, Core>) -> CmdResult<()> {
    core.clear_phone_links();
    Ok(())
}

// ----- Discover -------------------------------------------------------------------------------

#[tauri::command]
pub async fn hub_sources(core: State<'_, Core>) -> CmdResult<Vec<prism_core::hub::SourceInfo>> {
    Ok(core.hub_sources())
}

/// One page of what one source has; the window asks every source on its own, so a slow one
/// holds nobody up.
#[tauri::command]
pub async fn hub_search(
    core: State<'_, Core>,
    source: String,
    kind: String,
    query: String,
    page: usize,
    system: Option<String>,
) -> CmdResult<Vec<prism_core::hub::Found>> {
    core.hub_search(
        &source,
        &kind,
        &query,
        page,
        system.as_deref().unwrap_or_default(),
    )
    .await
    .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn hub_files(
    core: State<'_, Core>,
    found: prism_core::hub::Found,
) -> CmdResult<prism_core::hub::Opened> {
    core.hub_files(&found).await.map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn hub_download(
    core: State<'_, Core>,
    found: prism_core::hub::Found,
    files: Vec<prism_core::hub::FoundFile>,
    mode: Option<StartMode>,
) -> CmdResult<usize> {
    core.hub_download(&found, &files, mode.unwrap_or(StartMode::Now))
        .map(|l| l.len())
        .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn hub_check_source(
    core: State<'_, Core>,
    input: String,
) -> CmdResult<prism_core::hub::Checked> {
    core.hub_check_source(&input)
        .await
        .map_err(|e| format!("{e:#}"))
}

/// Searches with a source that isn't added yet.
#[tauri::command]
pub async fn hub_try_source(
    core: State<'_, Core>,
    recipe: String,
    words: String,
) -> CmdResult<prism_core::hub::Tried> {
    core.hub_try_source(&recipe, &words)
        .await
        .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn hub_recipe(core: State<'_, Core>, id: String) -> CmdResult<String> {
    core.hub_recipe(&id).map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn hub_export_sources(core: State<'_, Core>, path: PathBuf) -> CmdResult<()> {
    std::fs::write(path, core.hub_export_sources().map_err(err)?).map_err(err)
}

#[tauri::command]
pub async fn hub_read_sources(
    core: State<'_, Core>,
    path: PathBuf,
) -> CmdResult<Vec<prism_core::hub::Offered>> {
    let text = std::fs::read_to_string(path).map_err(err)?;
    core.hub_read_sources(&text).map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn hub_add_source(core: State<'_, Core>, recipe: String) -> CmdResult<()> {
    core.hub_add_source(&recipe).map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn hub_remove_source(core: State<'_, Core>, id: String) -> CmdResult<()> {
    core.hub_remove_source(&id).map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn hub_set_source(core: State<'_, Core>, id: String, on: bool) -> CmdResult<()> {
    core.hub_set_source(&id, on).map_err(|e| format!("{e:#}"))
}

// ----- followed topics ------------------------------------------------------------------------

#[tauri::command]
pub async fn hub_topics(core: State<'_, Core>) -> CmdResult<Vec<topics::TopicInfo>> {
    Ok(core.topics())
}

#[tauri::command]
pub async fn hub_follow_topic(
    core: State<'_, Core>,
    request: topics::TopicRequest,
) -> CmdResult<topics::TopicInfo> {
    core.follow_topic(request).map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn hub_change_topic(
    core: State<'_, Core>,
    id: String,
    change: topics::TopicChange,
) -> CmdResult<()> {
    core.change_topic(&id, change);
    Ok(())
}

#[tauri::command]
pub async fn hub_unfollow_topic(core: State<'_, Core>, id: String) -> CmdResult<()> {
    core.unfollow_topic(&id).map_err(err)
}

/// Looks at a topic now; returns how many works came, and how many wait.
#[tauri::command]
pub async fn hub_check_topic(core: State<'_, Core>, id: String) -> CmdResult<topics::Came> {
    core.check_topic(&id).await.map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn hub_take_waiting(core: State<'_, Core>, id: String, key: String) -> CmdResult<()> {
    let done = core.take_waiting(&id, &key).await;
    done.map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn hub_drop_waiting(core: State<'_, Core>, id: String, key: String) -> CmdResult<()> {
    core.drop_waiting(&id, &key);
    Ok(())
}

// ----- followed channels ----------------------------------------------------------------------

#[tauri::command]
pub async fn follows(core: State<'_, Core>) -> CmdResult<Vec<prism_core::follow::Follow>> {
    Ok(core.follows())
}

#[tauri::command]
pub async fn follow(
    core: State<'_, Core>,
    request: prism_core::follow::FollowRequest,
) -> CmdResult<prism_core::follow::Follow> {
    core.follow(request).await.map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn unfollow(core: State<'_, Core>, id: String) -> CmdResult<()> {
    core.unfollow(&id).map_err(err)
}

#[tauri::command]
pub async fn pause_follow(core: State<'_, Core>, id: String, paused: bool) -> CmdResult<()> {
    core.pause_follow(&id, paused);
    Ok(())
}

/// Looks at a channel now; returns how many videos were new.
#[tauri::command]
pub async fn check_follow(core: State<'_, Core>, id: String) -> CmdResult<usize> {
    core.check_follow(&id).await.map_err(|e| format!("{e:#}"))
}

/// Finished downloads whose file is gone from its folder (#225).
#[tauri::command]
pub async fn missing_files(core: State<'_, Core>) -> CmdResult<Vec<String>> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || core.missing_files())
        .await
        .map_err(|e| e.to_string())
}

/// Settings › Statistics.
#[tauri::command]
pub async fn statistics(core: State<'_, Core>) -> CmdResult<prism_core::stats::Statistics> {
    core.statistics().map_err(err)
}

#[tauri::command]
pub async fn clear_statistics(core: State<'_, Core>) -> CmdResult<()> {
    core.clear_statistics().map_err(err)
}

#[tauri::command]
pub async fn set_pinned(core: State<'_, Core>, ids: Vec<String>, pinned: bool) -> CmdResult<()> {
    core.set_pinned(&ids, pinned);
    Ok(())
}

#[tauri::command]
pub async fn video_file_exists(
    core: State<'_, Core>,
    save_dir: Option<PathBuf>,
    file_name: String,
    audio: bool,
) -> CmdResult<bool> {
    Ok(core.video_file_exists(save_dir, &file_name, audio))
}

#[tauri::command]
pub async fn cancel_video(core: State<'_, Core>, id: String) -> CmdResult<()> {
    core.cancel_video(&id);
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamArgs {
    stream: prism_core::events::SniffedStream,
    page_url: Option<String>,
    title: Option<String>,
}

#[tauri::command]
pub async fn add_stream(core: State<'_, Core>, args: StreamArgs) -> CmdResult<DownloadItem> {
    core.add_stream(args.stream, args.page_url, args.title, StartMode::Now)
        .map_err(err)
}

#[tauri::command]
pub async fn inspect_torrent(
    core: State<'_, Core>,
    source: prism_torrent::TorrentSource,
) -> CmdResult<prism_torrent::TorrentMeta> {
    core.inspect_torrent(source)
        .await
        .map_err(|e| format!("{e:#}"))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentFiles {
    meta: prism_torrent::TorrentMeta,
    selected: Vec<usize>,
}

#[tauri::command]
pub async fn torrent_files(core: State<'_, Core>, id: String) -> CmdResult<TorrentFiles> {
    let (meta, selected) = core
        .torrent_files(&id)
        .await
        .map_err(|e| format!("{e:#}"))?;
    Ok(TorrentFiles { meta, selected })
}

#[tauri::command]
pub async fn set_torrent_files(
    core: State<'_, Core>,
    id: String,
    files: Vec<usize>,
) -> CmdResult<()> {
    core.set_torrent_files(&id, files)
        .await
        .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn read_torrent_file(path: PathBuf) -> CmdResult<prism_torrent::TorrentSource> {
    let bytes = tokio::fs::read(&path).await.map_err(err)?;
    Ok(prism_torrent::TorrentSource::File(bytes))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddTorrentArgs {
    source: prism_torrent::TorrentSource,
    name: String,
    size: Option<u64>,
    only_files: Option<Vec<usize>>,
    save_dir: Option<PathBuf>,
    category: Option<String>,
    mode: Option<StartMode>,
}

#[tauri::command]
pub async fn add_torrent(core: State<'_, Core>, args: AddTorrentArgs) -> CmdResult<DownloadItem> {
    core.add_torrent(
        args.source,
        args.name,
        args.size,
        args.only_files,
        args.save_dir,
        args.category,
        args.mode.unwrap_or_default(),
    )
    .map_err(err)
}

// ----- "What's inside" a ZIP in the Download File window -------------------------------------

/// The files in the ZIP a Download File window is about to download. Errors are codes the
/// window explains (`zip:noRanges`, `zip:notZip`, `zip:protected`, …).
#[tauri::command]
pub async fn zip_contents(
    core: State<'_, Core>,
    id: String,
) -> CmdResult<Vec<prism_core::manager::ZipFile>> {
    core.zip_contents(&id).await.map_err(err)
}

/// Downloads one file of that ZIP into `dir`; returns where it was saved.
#[tauri::command]
pub async fn extract_zip_file(
    core: State<'_, Core>,
    id: String,
    index: u32,
    dir: PathBuf,
) -> CmdResult<PathBuf> {
    core.extract_zip_file(&id, index, &dir).await.map_err(err)
}

#[tauri::command]
pub async fn cancel_zip_file(core: State<'_, Core>, id: String, index: u32) -> CmdResult<()> {
    core.cancel_zip_file(&id, index);
    Ok(())
}

// ----- Hugging Face models (#29) ------------------------------------------------------------

/// Whether the OS puts a material (Mica / vibrancy) behind the window (see main.rs).
#[tauri::command]
pub fn native_material() -> bool {
    crate::native_material_supported()
}

#[tauri::command]
pub async fn hf_context(core: State<'_, Core>) -> CmdResult<prism_core::huggingface::Context> {
    Ok(core.hf_context())
}

/// Errors are codes the window explains (`hf:notFound`, `hf:needsToken`, …).
#[tauri::command]
pub async fn hf_repo(
    core: State<'_, Core>,
    input: String,
) -> CmdResult<prism_core::huggingface::Repo> {
    core.hf_repo(&input).await.map_err(err)
}

#[tauri::command]
pub async fn hf_search(
    core: State<'_, Core>,
    query: String,
) -> CmdResult<Vec<prism_core::huggingface::Hit>> {
    core.hf_search(&query).await.map_err(err)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HfPresentArgs {
    kind: prism_core::huggingface::RepoKind,
    id: String,
    sha: String,
    folder: PathBuf,
    files: Vec<prism_core::huggingface::RepoFile>,
}

#[tauri::command]
pub async fn hf_present(
    core: State<'_, Core>,
    args: HfPresentArgs,
) -> CmdResult<prism_core::huggingface::Present> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        core.hf_present(args.kind, &args.id, &args.sha, &args.folder, &args.files)
    })
    .await
    .map_err(err)
}

#[tauri::command]
pub async fn hf_add(
    core: State<'_, Core>,
    args: prism_core::huggingface::AddModel,
) -> CmdResult<usize> {
    core.hf_add(args).map_err(err)
}

// ----- Tools: convert, make smaller, ZIP -----------------------------------------------------

/// Read files for the Tools window (ffmpeg is downloaded first if there's none).
#[tauri::command]
pub async fn media_inspect(
    core: State<'_, Core>,
    paths: Vec<PathBuf>,
) -> CmdResult<Vec<prism_core::media::MediaInfo>> {
    Ok(core.media_inspect(paths).await)
}

/// The "Make smaller" estimate (no work done).
#[tauri::command]
pub fn media_plan(
    core: State<'_, Core>,
    files: Vec<prism_core::media::MediaInfo>,
    target_bytes: u64,
) -> Vec<prism_core::media::ShrinkPlan> {
    core.media_plan(&files, target_bytes)
}

#[tauri::command]
pub async fn media_start(
    core: State<'_, Core>,
    request: prism_core::media::MediaRequest,
) -> CmdResult<Vec<prism_core::media::MediaJob>> {
    core.media_start(request).map_err(err)
}

#[tauri::command]
pub fn media_cancel(core: State<'_, Core>, id: String) {
    core.media_cancel(&id);
}

#[tauri::command]
pub fn media_jobs(core: State<'_, Core>) -> Vec<prism_core::media::MediaJob> {
    core.media_jobs()
}

#[tauri::command]
pub fn media_clear(core: State<'_, Core>) -> Vec<prism_core::media::MediaJob> {
    core.media_clear()
}

/// Open (or bring forward) the Tools window: `{tab, paths?, preset?}`.
#[tauri::command]
pub async fn open_tools(app: AppHandle, request: serde_json::Value) -> CmdResult<()> {
    windows::open_tools(&app, &request).map_err(err)
}

/// Open a file (a Tools result). A file that's gone is an error, not a new folder.
#[tauri::command]
pub async fn open_file(app: AppHandle, path: PathBuf) -> CmdResult<()> {
    if !path.is_file() {
        return Err("The file isn’t there any more".into());
    }
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(err)
}

/// Show a file in its folder (or the folder, if the file is gone).
#[tauri::command]
pub async fn reveal_path(app: AppHandle, path: PathBuf) -> CmdResult<()> {
    if path.exists() {
        return app.opener().reveal_item_in_dir(&path).map_err(err);
    }
    let dir = path
        .parent()
        .filter(|d| d.is_dir())
        .ok_or("The folder isn’t there any more")?;
    app.opener()
        .open_path(dir.to_string_lossy(), None::<&str>)
        .map_err(err)
}

// ----- item control -----------------------------------------------------------------------

#[tauri::command]
pub async fn start_items(core: State<'_, Core>, ids: Vec<String>) -> CmdResult<()> {
    core.start_items(&ids);
    Ok(())
}

#[tauri::command]
pub async fn pause_items(core: State<'_, Core>, ids: Vec<String>) -> CmdResult<()> {
    core.pause_items(&ids);
    Ok(())
}

#[tauri::command]
pub async fn pause_all(core: State<'_, Core>) -> CmdResult<()> {
    core.pause_all();
    Ok(())
}

#[tauri::command]
pub async fn resume_all(core: State<'_, Core>) -> CmdResult<()> {
    core.resume_all();
    Ok(())
}

#[tauri::command]
pub async fn delete_items(
    core: State<'_, Core>,
    ids: Vec<String>,
    delete_files: bool,
    permanent: bool,
) -> CmdResult<()> {
    core.delete_items(&ids, delete_files, permanent)
        .await
        .map_err(err)
}

#[tauri::command]
pub async fn restore_items(core: State<'_, Core>, ids: Vec<String>) -> CmdResult<()> {
    core.restore_items(&ids);
    Ok(())
}

#[tauri::command]
pub async fn empty_trash(core: State<'_, Core>) -> CmdResult<()> {
    core.empty_trash().await.map_err(err)
}

#[tauri::command]
pub async fn remove_completed(core: State<'_, Core>) -> CmdResult<()> {
    core.remove_completed().await.map_err(err)
}

#[tauri::command]
pub async fn redownload(core: State<'_, Core>, id: String) -> CmdResult<()> {
    core.redownload(&id).map_err(err)
}

#[tauri::command]
pub async fn update_item(
    core: State<'_, Core>,
    id: String,
    patch: ItemPatch,
) -> CmdResult<DownloadItem> {
    core.update_item(&id, patch).map_err(err)
}

#[tauri::command]
pub async fn item_details(core: State<'_, Core>, id: String) -> CmdResult<Option<ItemDetails>> {
    Ok(core.item_details(&id))
}

#[tauri::command]
pub async fn open_item(core: State<'_, Core>, app: AppHandle, id: String) -> CmdResult<()> {
    let item = core.item(&id).ok_or("unknown item")?;
    let mut path = item.path();
    // A torrent whose files went straight into the save folder (#487).
    if item.kind == prism_core::model::ItemKind::Torrent && !path.exists() {
        path = item.save_dir;
    }
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(err)
}

/// "Extract" (the Download complete window, the list's "Extract here", "Enter password", #56,
/// #339): a finished archive goes into a new folder beside it, which opens when `open` says so.
/// `password` is tried instead of the saved ones and kept when `remember` is set and it fits.
/// What went wrong comes back as `reason` ("needsPassword", "missingParts", …), not an error.
#[tauri::command]
pub async fn extract_item(
    core: State<'_, Core>,
    app: AppHandle,
    id: String,
    password: Option<String>,
    remember: Option<bool>,
    open: Option<bool>,
) -> CmdResult<prism_core::manager::ExtractOutcome> {
    let core = core.inner().clone();
    let out = core
        .extract_item(&id, password, remember.unwrap_or(false))
        .await
        .map_err(|e| format!("{e:#}"))?;
    if open.unwrap_or(true)
        && let Some(dir) = &out.folder
    {
        app.opener()
            .open_path(dir.to_string_lossy(), None::<&str>)
            .map_err(err)?;
    }
    Ok(out)
}

#[tauri::command]
pub async fn reveal_item(core: State<'_, Core>, app: AppHandle, id: String) -> CmdResult<()> {
    reveal(&core, &app, &id)
}

/// Show a download's file in its folder (or the folder, if the file is gone).
pub fn reveal(core: &Core, app: &AppHandle, id: &str) -> CmdResult<()> {
    let item = core.item(id).ok_or("unknown item")?;
    let path = item.path();
    if path.exists() {
        app.opener().reveal_item_in_dir(&path).map_err(err)
    } else {
        std::fs::create_dir_all(&item.save_dir).ok();
        app.opener()
            .open_path(item.save_dir.to_string_lossy(), None::<&str>)
            .map_err(err)
    }
}

/// Start a native OS drag carrying the finished file, so it can be dropped into
/// WhatsApp, a chat, an e-mail or any folder in Explorer/Finder. Must be called
/// while the mouse button is still down (from the webview's `dragstart`).
#[tauri::command]
pub async fn start_file_drag(
    core: State<'_, Core>,
    window: tauri::WebviewWindow,
    id: String,
) -> CmdResult<()> {
    let item = core.item(&id).ok_or("unknown item")?;
    let path = item.path();
    if !path.exists() {
        return Err("file not found".into());
    }
    start_native_drag(window, core.inner().clone(), vec![(id, path)], false).await
}

/// Drags finished downloads out of the main list (#245): the files of `ids` that are finished and
/// still there. Like [`start_file_drag`], called from the webview's `dragstart`.
#[tauri::command]
pub async fn start_files_drag(
    core: State<'_, Core>,
    window: tauri::WebviewWindow,
    ids: Vec<String>,
) -> CmdResult<()> {
    let files: Vec<(String, PathBuf)> = ids
        .iter()
        .filter_map(|id| core.item(id))
        .filter(|item| item.status == prism_core::model::Status::Completed)
        .map(|item| (item.id.clone(), item.path()))
        .filter(|(_, path)| path.exists())
        .collect();
    if files.is_empty() {
        return Err("file not found".into());
    }
    start_native_drag(window, core.inner().clone(), files, false).await
}

/// Ends when the drag has started (macOS) or the file was dropped (Windows), with the reason
/// when it couldn't start: it used to fail without a word (#245).
///
/// Windows (#355): the files can be moved as well as copied, as Explorer decides (it moves
/// within a drive, copies to another; Shift and Ctrl choose). A download whose file was moved
/// follows it to its new folder (see `dragged`). macOS copies.
#[cfg(any(windows, target_os = "macos"))]
async fn start_native_drag(
    window: tauri::WebviewWindow,
    core: Core,
    files: Vec<(String, PathBuf)>,
    copy_only: bool,
) -> CmdResult<()> {
    const DRAG_ICON: &[u8] = include_bytes!("../icons/64x64.png");
    let target = window.clone();
    let paths: Vec<PathBuf> = files.iter().map(|(_, path)| path.clone()).collect();
    #[cfg(windows)]
    let (mode, on_drop) = {
        let app = window.app_handle().clone();
        let dragged = crate::dragged::dragged(files);
        let on_drop = move |result: drag::DragResult, _cursor: drag::CursorPosition| {
            if matches!(result, drag::DragResult::Moved) {
                crate::dragged::follow(app.clone(), core.clone(), dragged.clone());
            }
        };
        let mode = if copy_only {
            drag::DragMode::Copy
        } else {
            drag::DragMode::CopyOrMove
        };
        (mode, on_drop)
    };
    #[cfg(not(windows))]
    let (mode, on_drop) = {
        let _ = (core, files, copy_only);
        (
            drag::DragMode::Copy,
            |_result: drag::DragResult, _cursor: drag::CursorPosition| {},
        )
    };
    let (done, outcome) = tokio::sync::oneshot::channel::<CmdResult<()>>();
    // OLE DoDragDrop (Windows) and NSDraggingSession (macOS) both have to run on the UI thread.
    window
        .run_on_main_thread(move || {
            // Windows: DoDragDrop started with the button already let go (a quick flick, the
            // call came late) waits for the next mouse move and the window stops responding
            // until then; that move would also drop the file wherever the pointer is.
            #[cfg(windows)]
            if !mouse_button_down() {
                tracing::debug!("file drag: the mouse button is up, nothing to drag");
                let _ = done.send(Ok(()));
                return;
            }
            // The drag library unwraps when Windows can't make the shell's data for a file: a
            // panic here would end the app (#245), so it ends only the drag (the log has it).
            let started = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                drag::start_drag(
                    &target,
                    drag::DragItem::Files(paths),
                    drag::Image::Raw(DRAG_ICON.to_vec()),
                    on_drop,
                    drag::Options {
                        mode,
                        ..Default::default()
                    },
                )
            }));
            let result = match started {
                Ok(Ok(())) => Ok(()),
                Ok(Err(e)) => {
                    tracing::warn!("file drag failed: {e}");
                    Err(e.to_string())
                }
                Err(_) => {
                    tracing::error!("file drag failed: the drag library panicked");
                    Err("the system could not hand the file over for dragging".into())
                }
            };
            let _ = done.send(result);
        })
        .map_err(err)?;
    // No answer: the app is closing, there is nothing to tell.
    outcome.await.unwrap_or(Ok(()))
}

/// Whether a mouse button is held. Physical buttons: with swapped buttons the primary one is
/// the right one, so either counts.
#[cfg(windows)]
fn mouse_button_down() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON,
    };
    // The high bit (a negative value) means "down now".
    unsafe { GetAsyncKeyState(VK_LBUTTON as i32) < 0 || GetAsyncKeyState(VK_RBUTTON as i32) < 0 }
}

#[cfg(not(any(windows, target_os = "macos")))]
async fn start_native_drag(
    _window: tauri::WebviewWindow,
    _core: Core,
    _files: Vec<(String, PathBuf)>,
    _copy_only: bool,
) -> CmdResult<()> {
    Err("dragging files out is not supported on this platform yet".into())
}

#[tauri::command]
pub async fn open_path(app: AppHandle, path: PathBuf) -> CmdResult<()> {
    if !path.exists() {
        std::fs::create_dir_all(&path).map_err(err)?;
    }
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(err)
}

// ----- queues & categories ----------------------------------------------------------------

#[tauri::command]
pub async fn assign_to_queue(
    core: State<'_, Core>,
    ids: Vec<String>,
    queue_id: Option<String>,
) -> CmdResult<()> {
    core.assign_to_queue(&ids, queue_id);
    Ok(())
}

/// Returns `[moved, kept]`.
#[tauri::command]
pub async fn move_to_folder(
    core: State<'_, Core>,
    ids: Vec<String>,
    dir: String,
) -> CmdResult<(usize, usize)> {
    let core = core.inner().clone();
    tokio::task::spawn_blocking(move || core.move_to_folder(&ids, std::path::Path::new(&dir)))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn move_in_queue(core: State<'_, Core>, ids: Vec<String>, delta: i64) -> CmdResult<()> {
    core.move_in_queue(&ids, delta);
    Ok(())
}

#[tauri::command]
pub async fn upsert_queue(
    core: State<'_, Core>,
    app: AppHandle,
    queue: Queue,
) -> CmdResult<Vec<Queue>> {
    let r = core.upsert_queue(queue).map_err(err);
    core.arm_wake_timers();
    let _ = app;
    r
}

#[tauri::command]
pub async fn delete_queue(core: State<'_, Core>, id: String) -> CmdResult<Vec<Queue>> {
    core.delete_queue(&id).map_err(err)
}

#[tauri::command]
pub async fn start_queue(core: State<'_, Core>, id: String) -> CmdResult<()> {
    core.start_queue(&id);
    Ok(())
}

#[tauri::command]
pub async fn stop_queue(core: State<'_, Core>, id: String) -> CmdResult<()> {
    core.stop_queue(&id);
    Ok(())
}

#[tauri::command]
pub async fn next_schedule_runs(core: State<'_, Core>) -> CmdResult<Vec<(String, Option<String>)>> {
    Ok(core.next_schedule_runs())
}

/// "When everything is done" (#467), for this run of Prism only.
#[tauri::command]
pub async fn when_done(core: State<'_, Core>) -> CmdResult<prism_core::model::PostAction> {
    Ok(core.when_done())
}

#[tauri::command]
pub async fn set_when_done(
    core: State<'_, Core>,
    action: prism_core::model::PostAction,
) -> CmdResult<()> {
    core.set_when_done(action);
    Ok(())
}

#[tauri::command]
pub async fn cancel_post_action(core: State<'_, Core>) -> CmdResult<()> {
    core.cancel_post_action();
    Ok(())
}

#[tauri::command]
pub async fn upsert_category(
    core: State<'_, Core>,
    category: Category,
) -> CmdResult<Vec<Category>> {
    core.upsert_category(category).map_err(err)
}

#[tauri::command]
pub async fn delete_category(core: State<'_, Core>, id: String) -> CmdResult<Vec<Category>> {
    core.delete_category(&id).map_err(err)
}

// ----- grabber ------------------------------------------------------------------------------

#[tauri::command]
pub async fn grabber_projects(core: State<'_, Core>) -> CmdResult<Vec<GrabberProject>> {
    Ok(core.grabber_projects())
}

#[tauri::command]
pub async fn start_grabber(
    core: State<'_, Core>,
    project_id: Option<String>,
    name: String,
    config: GrabberConfig,
) -> CmdResult<GrabberProject> {
    core.start_grabber(project_id, name, config).map_err(err)
}

#[tauri::command]
pub async fn stop_grabber(core: State<'_, Core>, project_id: String) -> CmdResult<()> {
    core.stop_grabber(&project_id);
    Ok(())
}

#[tauri::command]
pub async fn delete_grabber_project(core: State<'_, Core>, project_id: String) -> CmdResult<()> {
    core.delete_grabber_project(&project_id).map_err(err)
}

#[tauri::command]
pub async fn download_grabbed(
    core: State<'_, Core>,
    project_id: String,
    urls: Vec<String>,
    save_dir: Option<PathBuf>,
    keep_structure: bool,
    mode: Option<StartMode>,
) -> CmdResult<usize> {
    core.download_grabbed(
        &project_id,
        &urls,
        save_dir,
        keep_structure,
        mode.unwrap_or(StartMode::Now),
    )
    .map(|v| v.len())
    .map_err(err)
}

// ----- import / export ----------------------------------------------------------------------

#[tauri::command]
pub async fn export_list(core: State<'_, Core>, path: PathBuf) -> CmdResult<()> {
    std::fs::write(path, core.export_list().map_err(err)?).map_err(err)
}

#[tauri::command]
pub async fn import_list(core: State<'_, Core>, path: PathBuf) -> CmdResult<usize> {
    let text = std::fs::read_to_string(path).map_err(err)?;
    core.import_list(&text).map_err(err)
}

#[tauri::command]
pub async fn export_settings(core: State<'_, Core>, path: PathBuf) -> CmdResult<()> {
    std::fs::write(path, core.export_settings().map_err(err)?).map_err(err)
}

#[tauri::command]
pub async fn import_settings(
    core: State<'_, Core>,
    app: AppHandle,
    path: PathBuf,
) -> CmdResult<Settings> {
    let text = std::fs::read_to_string(path).map_err(err)?;
    let s = core.import_settings(&text).map_err(err)?;
    crate::apply_shell_settings(&app, &s);
    Ok(s)
}

#[tauri::command]
pub async fn export_diagnostics(core: State<'_, Core>, path: PathBuf) -> CmdResult<()> {
    core.export_diagnostics(&path).map_err(err)
}

// ----- tools & integration -----------------------------------------------------------------

#[tauri::command]
pub async fn tool_status(core: State<'_, Core>) -> CmdResult<serde_json::Value> {
    Ok(core.tool_status().await)
}

#[tauri::command]
pub async fn ensure_tools(core: State<'_, Core>) -> CmdResult<serde_json::Value> {
    core.ensure_tools().await.map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn update_ytdlp(core: State<'_, Core>) -> CmdResult<serde_json::Value> {
    core.update_ytdlp().await.map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn integration_status(core: State<'_, Core>) -> CmdResult<serde_json::Value> {
    Ok(with_extension_state(crate::integration::status(), &core))
}

#[tauri::command]
pub async fn repair_integration(core: State<'_, Core>) -> CmdResult<serde_json::Value> {
    crate::integration::register()
        .map(|s| with_extension_state(s, &core))
        .map_err(err)
}

fn with_extension_state(mut status: serde_json::Value, core: &Core) -> serde_json::Value {
    let seen = core.extension_last_seen();
    status["lastSeen"] = serde_json::json!(seen);
    // The extension says hello on browser start and every few minutes while active.
    status["extensionConnected"] =
        serde_json::json!(seen.is_some_and(|t| now_ms() - t < 10 * 60 * 1000));
    // The browser keeps running an unpacked extension's old files until it is reloaded.
    status["extensionVersion"] = serde_json::json!(core.extension_version());
    status["extensionInstallType"] = serde_json::json!(core.extension_install_type());
    status["extensionOutdated"] = serde_json::json!(core.extension_outdated());
    status["appVersion"] = serde_json::json!(prism_core::APP_VERSION);
    status
}

#[tauri::command]
pub async fn extension_dir(app: AppHandle) -> CmdResult<Option<PathBuf>> {
    Ok(crate::integration::extension_dir(&app))
}

#[tauri::command]
pub async fn extension_folder(app: AppHandle, firefox: bool) -> CmdResult<Option<PathBuf>> {
    Ok(crate::integration::extension_folder(&app, firefox))
}

#[tauri::command]
pub async fn open_browser(browser: String) -> CmdResult<()> {
    crate::integration::open_browser(&browser)
}

/// Opens the browser's extensions page; `false` when only the browser itself could be opened.
#[tauri::command]
pub async fn open_extensions_page(browser: String) -> CmdResult<bool> {
    crate::integration::open_extensions_page(&browser)
}

/// Drags the unpacked extension onto the browser's extensions page, which installs it there.
/// Always a copy: the browser keeps loading it from ADM's folder. Like [`start_file_drag`],
/// called from the webview's `dragstart`.
#[tauri::command]
pub async fn start_extension_drag(
    app: AppHandle,
    core: State<'_, Core>,
    window: tauri::WebviewWindow,
) -> CmdResult<()> {
    let folder = crate::integration::extension_folder(&app, false)
        .filter(|f| f.exists())
        .ok_or("the extension's folder is missing")?;
    start_native_drag(
        window,
        core.inner().clone(),
        vec![(String::new(), folder)],
        true,
    )
    .await
}

/// Opens Prism's Chrome Web Store page in `browser`, or in the default browser when that one
/// can't be started.
/// Linux: plays a sound through the system's player (Settings › Sounds' preview); elsewhere the
/// window plays it itself.
/// A sound file of the user's own, for the window to play (#67). Only the files chosen in
/// Settings › Sounds are read, and only audio files of a sound's size.
#[tauri::command]
pub async fn read_sound_file(
    core: State<'_, Core>,
    path: String,
) -> CmdResult<tauri::ipc::Response> {
    const MAX: u64 = 8 * 1024 * 1024;
    if !core.settings().sounds.is_custom_file(&path) {
        return Err("not a chosen sound file".into());
    }
    let p = std::path::PathBuf::from(&path);
    let ext = p
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if !prism_core::settings::SOUND_FILE_EXTENSIONS.contains(&ext.as_str()) {
        return Err("not an audio file".into());
    }
    let len = std::fs::metadata(&p).map_err(|e| e.to_string())?.len();
    if len > MAX {
        return Err("the sound file is too large".into());
    }
    let bytes = std::fs::read(&p).map_err(|e| e.to_string())?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
pub async fn play_sound(
    core: State<'_, Core>,
    kind: String,
    complete_sound: Option<String>,
) -> CmdResult<()> {
    #[cfg(target_os = "linux")]
    {
        let s = core.settings().sounds;
        let complete = complete_sound.unwrap_or(s.complete_sound.clone());
        let custom = s
            .custom_file(&kind, &complete)
            .map(std::path::PathBuf::from);
        crate::sound::play(&kind, &complete, s.volume, custom);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (core, kind, complete_sound);
    Ok(())
}

#[tauri::command]
pub async fn open_extension_store(app: AppHandle, browser: String) -> CmdResult<()> {
    if crate::integration::open_extension_store(&browser).is_ok() {
        return Ok(());
    }
    let url =
        crate::integration::store_url(&browser).ok_or("ADM isn't in this browser's store yet")?;
    app.opener().open_url(url, None::<&str>).map_err(err)
}

// ----- shell / windows ---------------------------------------------------------------------

#[tauri::command]
pub async fn open_details(app: AppHandle, id: String) -> CmdResult<()> {
    windows::open_details(&app, &id).map_err(err)
}

#[tauri::command]
pub async fn open_window(app: AppHandle, kind: String, id: Option<String>) -> CmdResult<()> {
    windows::open(&app, &kind, id.as_deref()).map_err(err)
}

/// Closes the calling window for good (a dialog; the main window has its own close request).
#[tauri::command]
pub async fn dispose_window(window: tauri::WebviewWindow) -> CmdResult<()> {
    if window.label() != "main" {
        windows::dispose(&window);
    }
    Ok(())
}

/// The wheel, around the window that asks (the drop zone).
#[tauri::command]
pub async fn open_wheel(window: tauri::WebviewWindow) -> CmdResult<()> {
    let at = window
        .outer_position()
        .and_then(|p| {
            let s = window.outer_size()?;
            Ok(tauri::PhysicalPosition::new(
                p.x as f64 + s.width as f64 / 2.0,
                p.y as f64 + s.height as f64 / 2.0,
            ))
        })
        .ok();
    crate::wheel::open(window.app_handle(), at).map_err(err)
}

#[tauri::command]
pub async fn hide_wheel(app: AppHandle) -> CmdResult<()> {
    crate::wheel::hide(&app);
    Ok(())
}

#[tauri::command]
pub async fn toggle_mini(app: AppHandle) -> CmdResult<bool> {
    windows::toggle_mini(&app).map_err(err)
}

#[tauri::command]
pub async fn main_window_starts_visible(core: State<'_, Core>) -> CmdResult<bool> {
    // The main window is created hidden and the UI shows it after its first paint, unless
    // Prism started in the background (autostart) or "Start minimized" is on: then it stays
    // in the tray until the user opens it. A main window created again (after it was closed in
    // the tray, see windows::release_main_later) is one the user asked for.
    use std::sync::atomic::Ordering;
    let background = crate::STARTED_IN_BACKGROUND.load(Ordering::Relaxed);
    Ok(crate::windows::MAIN_WANTED.load(Ordering::SeqCst)
        || core.settings().general.starts_with_main_window(background))
}

/// Identifies this run of Prism, so a main window created again after a while in the tray can
/// keep choices that last until Prism quits (an update postponed with "Later").
#[tauri::command]
pub fn app_run_id() -> u64 {
    static RUN: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *RUN.get_or_init(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(1)
    })
}

/// The language the UI shows (already resolved from the setting), for the tray and notifications.
#[tauri::command]
pub async fn set_ui_language(
    app: AppHandle,
    core: State<'_, Core>,
    language: String,
) -> CmdResult<()> {
    core.addon_language(&language);
    if crate::i18n::set_language(&language) {
        crate::tray::relabel(&app);
    }
    Ok(())
}

/// Settings › General › "Remove downloads whose files were deleted" (the main window asks when it
/// comes to the front). Returns how many were removed.
#[tauri::command]
pub async fn remove_deleted_files(core: State<'_, Core>) -> CmdResult<usize> {
    Ok(core.remove_deleted_files().await)
}

/// "Remove finished downloads from the list after…" right after it's changed (#224).
#[tauri::command]
pub async fn remove_old_finished(core: State<'_, Core>) -> CmdResult<usize> {
    Ok(core.remove_old_finished().await)
}

#[tauri::command]
pub async fn show_main(app: AppHandle) -> CmdResult<()> {
    windows::show_main(&app);
    Ok(())
}

#[tauri::command]
pub async fn set_autostart(app: AppHandle, enabled: bool) -> CmdResult<bool> {
    use tauri_plugin_autostart::ManagerExt;
    if let Some(result) = crate::packaged::set_autostart(enabled) {
        return result;
    }
    let al = app.autolaunch();
    if enabled { al.enable() } else { al.disable() }.map_err(err)?;
    #[cfg(target_os = "linux")]
    if enabled {
        crate::appimage::fix_autostart_entry(&app.package_info().name);
    }
    al.is_enabled().map_err(err)
}

#[tauri::command]
pub async fn quit_app(app: AppHandle) {
    crate::quit(&app).await
}

#[tauri::command]
pub async fn free_space(path: PathBuf) -> CmdResult<Option<u64>> {
    Ok(prism_core::platform::available_space(&path))
}

#[tauri::command]
pub async fn clipboard_read() -> CmdResult<String> {
    Ok({
        arboard::Clipboard::new()
            .and_then(|mut c| c.get_text())
            .unwrap_or_default()
    })
}

#[tauri::command]
pub async fn clipboard_write(text: String) -> CmdResult<()> {
    arboard::Clipboard::new()
        .and_then(|mut c| c.set_text(text))
        .map_err(err)
}

#[tauri::command]
pub async fn data_dir(app: AppHandle) -> CmdResult<PathBuf> {
    Ok(crate::packaged::shown_data_dir(
        app.state::<Core>().data_dir(),
    ))
}
