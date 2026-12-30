//! In-app updates: GitHub's `latest.json` → download the signed package → checkpoint every
//! download → install → restart into the new version.

use std::sync::atomic::Ordering;

use prism_core::manager::Core;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::UpdaterExt;

use crate::commands::CmdResult;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub current: String,
    pub notes: Option<String>,
    /// `false` where the app can't replace itself (deb/rpm, portable): offer the website instead.
    pub can_install: bool,
}

/// Only installs the updater can replace in place: the per-user setup (NSIS), the macOS app
/// and the AppImage. MSI (per-machine) would get a second, per-user copy, deb/rpm belong to the
/// package manager and the portable zip must stay portable — those get the website instead.
fn can_self_update() -> bool {
    use tauri::utils::config::BundleType;
    // Microsoft Store installs are updated by the Store.
    if crate::packaged::is_packaged() {
        return false;
    }
    let portable = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("portable.txt").exists()))
        .unwrap_or(false);
    if portable {
        return false;
    }
    match tauri::utils::platform::bundle_type() {
        Some(BundleType::Nsis | BundleType::App) => true,
        Some(BundleType::AppImage) => std::env::var_os("APPIMAGE").is_some(),
        _ => false,
    }
}

/// Translated by the update banner (`UpdateBanner.tsx`).
const READ_ONLY: &str = "Prism runs from a place where it can't be replaced. Move it to the Applications folder, open it from there and update again.";

/// The same for a Prism that already is in Applications: macOS still runs it from a read-only
/// copy while it carries the mark of a downloaded file (#450).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const QUARANTINED: &str = "macOS runs Prism from a read-only copy, although it is in the Applications folder. Quit Prism, run this in Terminal, then open Prism and update again: xattr -dr com.apple.quarantine /Applications/Prism.app";

/// What to say when Prism can't replace itself on a Mac.
fn read_only() -> &'static str {
    if cfg!(target_os = "macos") && std::path::Path::new("/Applications/ADM.app").exists() {
        QUARANTINED
    } else {
        READ_ONLY
    }
}

/// Why an update couldn't be put in place: "Read-only file system" (Prism opened from the disk
/// image or from Downloads) gets words that help.
#[cfg_attr(windows, allow(dead_code))]
fn install_error(e: &str) -> String {
    if e.contains("os error 30") || e.contains("Read-only file system") {
        return read_only().into();
    }
    format!("Install failed: {e}")
}

/// Where the updater looks for `latest.json`, out of tauri.conf.json (`plugins.updater`): the only
/// place that names the address and the public half of ADM's signing key. Without either there is
/// nothing to update from, and nothing is asked.
fn endpoint(app: &AppHandle) -> Option<String> {
    endpoint_in(app.config().plugins.0.get("updater")?)
}

fn endpoint_in(updater: &serde_json::Value) -> Option<String> {
    let text = |v: &serde_json::Value| v.as_str().filter(|s| !s.is_empty()).map(String::from);
    text(updater.get("pubkey")?)?;
    text(updater.get("endpoints")?.get(0)?)
}

/// The page with every release, for the buttons that open it; `None`: this ADM has no updates.
#[tauri::command]
pub fn update_source(app: AppHandle) -> Option<String> {
    // The Store installs updates itself.
    if crate::packaged::is_packaged() {
        return None;
    }
    endpoint(&app).map(|e| page_of(&e))
}

fn page_of(endpoint: &str) -> String {
    let page = endpoint.trim_end_matches("/latest.json");
    page.trim_end_matches("/latest/download").to_string()
}

/// The updater, through the proxy set in Settings › Proxy (#381). Without one it keeps its
/// own behaviour: the system proxy.
fn updater(app: &AppHandle) -> Result<tauri_plugin_updater::Updater, String> {
    let endpoint = endpoint(app).ok_or("ADM has no releases to update from yet.")?;
    let mut builder = app.updater_builder();
    if let Some(core) = app.try_state::<Core>()
        && let Some(proxy) = core.proxy_url_for(&endpoint)
    {
        match url::Url::parse(&proxy) {
            Ok(url) => builder = builder.proxy(url),
            Err(e) => tracing::warn!("update check: proxy ignored: {e}"),
        }
    }
    builder.build().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn check_update(app: AppHandle) -> CmdResult<Option<UpdateInfo>> {
    // The Store installs updates itself: never offer a download from GitHub there.
    if endpoint(&app).is_none() || crate::packaged::is_packaged() {
        return Ok(None);
    }
    let update = updater(&app)?.check().await.map_err(|e| {
        tracing::info!("update check failed: {e}");
        e.to_string()
    })?;
    Ok(update.map(|u| UpdateInfo {
        version: u.version.clone(),
        current: u.current_version.clone(),
        notes: u.body.clone(),
        can_install: can_self_update(),
    }))
}

#[tauri::command]
pub async fn install_update(app: AppHandle) -> CmdResult<()> {
    if !can_self_update() {
        return Err("This installation is updated by your package manager or by hand.".into());
    }
    // macOS runs an app opened right from Downloads from a read-only copy (App Translocation):
    // nothing can be replaced there, so don't download the update first.
    if std::env::current_exe().is_ok_and(|p| p.to_string_lossy().contains("/AppTranslocation/")) {
        return Err(read_only().into());
    }
    let update = updater(&app)?
        .check()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Prism is up to date.")?;
    tracing::info!("downloading update {}", update.version);
    let mut received = 0u64;
    let bytes = update
        .download(
            |chunk, total| {
                received += chunk as u64;
                let _ = app.emit("update-progress", (received, total));
            },
            || {},
        )
        .await
        .map_err(|e| format!("Download failed: {e}"))?;
    install_and_restart(&app, update, bytes).await
}

/// Windows: the installer replaces the running app and exits it, so everything is saved
/// first (and the app restarts itself if the installer can't be started). macOS/Linux: the
/// bundle is replaced in place first, so a failure leaves the app fully working.
async fn install_and_restart(
    app: &AppHandle,
    update: tauri_plugin_updater::Update,
    bytes: Vec<u8>,
) -> CmdResult<()> {
    #[cfg(windows)]
    {
        shutdown_for_restart(app).await;
        tracing::info!("installing update {}", update.version);
        if let Err(e) = update.install(bytes) {
            tracing::error!("installing the update failed: {e}");
        }
        restart_with_window(app);
    }
    #[cfg(not(windows))]
    {
        tracing::info!("installing update {}", update.version);
        update
            .install(bytes)
            .map_err(|e| install_error(&e.to_string()))?;
        #[cfg(target_os = "macos")]
        clear_quarantine().await;
        shutdown_for_restart(app).await;
        restart_with_window(app);
    }
}

/// macOS: an update installed over an app that was downloaded by a browser could come out
/// quarantined, and Gatekeeper then refused to open it (#406). The user already allowed Prism
/// and the updater has checked the update's signature, so its own bundle is let go, as other
/// Mac updaters do.
#[cfg(target_os = "macos")]
async fn clear_quarantine() {
    let Some(bundle) = std::env::current_exe().ok().and_then(|exe| {
        exe.ancestors()
            .find(|p| p.extension().is_some_and(|e| e == "app"))
            .map(std::path::Path::to_path_buf)
    }) else {
        return;
    };
    let done = tokio::process::Command::new("/usr/bin/xattr")
        .args(["-dr", "com.apple.quarantine"])
        .arg(&bundle)
        .output()
        .await;
    match done {
        Ok(o) if o.status.success() => tracing::info!("the update can open right away"),
        Ok(o) => tracing::info!("xattr: {}", String::from_utf8_lossy(&o.stderr).trim()),
        Err(e) => tracing::warn!("xattr: {e}"),
    }
}

/// Starts the new version with its window open. The update was installed from the window, but a
/// restart passes on this run's arguments, and a Prism that started at login has `--background`:
/// on a Mac the new version then came up with only its Dock icon. Done on the main thread, as
/// Tauri's own restart does (its tray icons must be dropped there).
fn restart_with_window(app: &AppHandle) -> ! {
    let mut env = app.env();
    env.args_os
        .retain(|a| a != "--background" && a != "--minimized");
    let handle = app.clone();
    let on_main = app.run_on_main_thread(move || {
        handle.cleanup_before_exit();
        tauri::process::restart(&env);
    });
    if on_main.is_err() {
        // No event loop to run it: Tauri's own restart, with the arguments as they are.
        app.restart();
    }
    loop {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
}

/// Checkpoint every download and remember what was running, so it continues after the restart.
async fn shutdown_for_restart(app: &AppHandle) {
    crate::QUITTING.store(true, Ordering::SeqCst);
    if let Some(core) = app.try_state::<Core>() {
        core.shutdown_for_restart().await;
    }
}

/// A build made to try updates (`ADM_TRY_UPDATE` set while compiling, see scripts/try-update.py)
/// installs one as soon as `try-update` appears in its data folder, on systems where nobody can
/// press the button. No release is built this way.
pub fn try_when_asked(app: &AppHandle) {
    if option_env!("ADM_TRY_UPDATE").is_none() {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let version = app.package_info().version.to_string();
        tracing::info!("trying updates: this is version {version}");
        let asked = prism_core::paths::data_dir().join("try-update");
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            if std::fs::remove_file(&asked).is_ok()
                && let Err(e) = install_update(app.clone()).await
            {
                tracing::info!("trying updates: refused: {e}");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn updates_need_an_address_and_a_key() {
        let at = "https://github.com/a/b/releases/latest/download/latest.json";
        let own = json!({"pubkey": "k", "endpoints": [at]});
        assert_eq!(endpoint_in(&own).as_deref(), Some(at));
        for less in [
            json!({"pubkey": "", "endpoints": [at]}),
            json!({"pubkey": "k", "endpoints": []}),
            json!({"pubkey": "k", "endpoints": [""]}),
            json!({"endpoints": [at]}),
        ] {
            assert!(endpoint_in(&less).is_none(), "{less}");
        }
        assert_eq!(page_of(at), "https://github.com/a/b/releases");
    }

    /// The app never takes Prism's releases, nor a signature that doesn't say its version.
    #[test]
    fn the_config_leads_to_adm_alone() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let updater = &conf["plugins"]["updater"];
        assert_eq!(updater["requireSignedVersion"], true);
        assert!(updater.get("dangerousInsecureTransportProtocol").is_none());
        for e in updater["endpoints"].as_array().unwrap() {
            let own = "https://github.com/alamaviinfo-cloud/";
            assert!(e.as_str().unwrap().starts_with(own), "{e}");
        }
    }
}
