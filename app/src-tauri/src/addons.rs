//! The windows' side of add-ons: their commands, and their pictures, which only ADM fetches.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use prism_core::addons::list::Community;
use prism_core::addons::{AddonInfo, AddonOffer, LogLine, Part, SourceCard};
use prism_core::manager::Core;
use serde_json::Value;
use tauri::http::{Response, StatusCode, header};
use tauri::{AppHandle, Manager, Runtime, State, UriSchemeContext, UriSchemeResponder};

use crate::commands::CmdResult;

/// The scheme of the pictures. The page's `img-src` names it too (`tauri.conf.json`).
pub const PICTURES: &str = "adm-img";

/// A clicked add-on link the main window hasn't shown yet: it may have to be opened for it.
static LINK: Mutex<Option<String>> = Mutex::new(None);

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Shows an add-on somebody clicked a link to; the main window takes it from here.
pub fn show_link(app: &AppHandle, url: &str) {
    if let Ok(mut link) = LINK.lock() {
        *link = Some(url.into());
    }
    crate::windows::show_main(app);
}

#[tauri::command]
pub fn addon_link_waiting() -> Option<String> {
    LINK.lock().ok()?.take()
}

#[tauri::command]
pub async fn addons(core: State<'_, Core>) -> CmdResult<Vec<AddonInfo>> {
    Ok(core.addons())
}

#[tauri::command]
pub async fn addon_offer_link(core: State<'_, Core>, url: String) -> CmdResult<AddonOffer> {
    core.addon_offer_link(&url).await.map_err(err)
}

#[tauri::command]
pub async fn addon_offer_file(core: State<'_, Core>, path: PathBuf) -> CmdResult<AddonOffer> {
    core.addon_offer_file(&path).map_err(err)
}

#[tauri::command]
pub async fn addon_offer_folder(core: State<'_, Core>, path: PathBuf) -> CmdResult<AddonOffer> {
    core.addon_offer_folder(&path).map_err(err)
}

/// The community's add-ons; `anew` asks for the list even when the last one is from today.
#[tauri::command]
pub async fn addon_list(core: State<'_, Core>, anew: bool) -> CmdResult<Community> {
    core.addon_list(anew).await.map_err(err)
}

/// The same from the last good list, at once.
#[tauri::command]
pub async fn addon_list_kept(core: State<'_, Core>) -> CmdResult<Community> {
    Ok(core.addon_list_kept())
}

#[tauri::command]
pub async fn addon_offer_listed(core: State<'_, Core>, id: String) -> CmdResult<AddonOffer> {
    core.addon_offer_listed(&id).await.map_err(err)
}

#[tauri::command]
pub async fn addon_offer_update(core: State<'_, Core>, id: String) -> CmdResult<AddonOffer> {
    core.addon_offer_update(&id).await.map_err(err)
}

#[tauri::command]
pub async fn addon_look_for_updates(core: State<'_, Core>) -> CmdResult<()> {
    core.addon_look_for_updates().await;
    Ok(())
}

#[tauri::command]
pub async fn addon_install(core: State<'_, Core>, draft: String) -> CmdResult<AddonInfo> {
    core.addon_install(&draft).map_err(err)
}

#[tauri::command]
pub async fn addon_set(core: State<'_, Core>, id: String, on: bool) -> CmdResult<()> {
    core.addon_set(&id, on).map_err(err)
}

#[tauri::command]
pub async fn addon_configure(
    core: State<'_, Core>,
    id: String,
    values: BTreeMap<String, Value>,
) -> CmdResult<()> {
    core.addon_configure(&id, values).map_err(err)
}

#[tauri::command]
pub async fn addon_screen(
    core: State<'_, Core>,
    id: String,
    screen: String,
    state: Value,
) -> CmdResult<Vec<Part>> {
    core.addon_screen(&id, &screen, state).await.map_err(err)
}

#[tauri::command]
pub async fn addon_remove(core: State<'_, Core>, id: String) -> CmdResult<()> {
    core.addon_remove(&id).map_err(err)
}

#[tauri::command]
pub async fn addon_log(core: State<'_, Core>, id: String) -> CmdResult<Vec<LogLine>> {
    Ok(core.addon_log(&id))
}

#[tauri::command]
pub async fn addon_pack_folder(
    core: State<'_, Core>,
    folder: PathBuf,
    to: PathBuf,
) -> CmdResult<()> {
    core.addon_pack_folder(&folder, &to).map_err(err)
}

#[tauri::command]
pub async fn addon_pack_source(
    core: State<'_, Core>,
    source: String,
    card: SourceCard,
    sure: bool,
    to: PathBuf,
) -> CmdResult<Vec<String>> {
    core.addon_pack_source(&source, &card, sure, &to)
        .await
        .map_err(err)
}

/// `/<id>` is the icon of an add-on, `/<id>?u=<address>` a picture of a work it found.
fn asked(uri: &tauri::http::Uri) -> Option<(String, Option<String>)> {
    let id = uri.path().strip_prefix('/').filter(|id| !id.is_empty())?;
    let query = uri.query().unwrap_or_default();
    let url = url::form_urlencoded::parse(query.as_bytes()).find(|(k, _)| k == "u");
    Some((id.into(), url.map(|(_, v)| v.into_owned())))
}

pub fn serve_picture<R: Runtime>(
    ctx: UriSchemeContext<'_, R>,
    request: tauri::http::Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let core = ctx
        .app_handle()
        .try_state::<Core>()
        .map(|c| c.inner().clone());
    let asked = asked(request.uri());
    tauri::async_runtime::spawn(async move {
        let picture = match (core, asked) {
            (Some(core), Some((id, url))) => core.addon_picture(&id, url.as_deref()).await.ok(),
            _ => None,
        };
        let answer = match picture {
            Some((sort, bytes)) => Response::builder()
                .header(header::CONTENT_TYPE, sort)
                .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
                .header(header::CACHE_CONTROL, "no-store")
                .body(bytes.to_vec()),
            None => Response::builder()
                .status(StatusCode::NOT_FOUND)
                .body(Vec::new()),
        };
        if let Ok(answer) = answer {
            responder.respond(answer);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::asked;

    #[test]
    fn a_picture_address_comes_through_whole() {
        let of = |s: &str| asked(&s.parse().unwrap());
        let icon = Some(("ornek".to_string(), None));
        assert_eq!(of("adm-img://localhost/ornek?v=1.0"), icon);
        assert_eq!(of("http://adm-img.localhost/ornek"), icon);
        let url = "https://a.org/كىتاب.jpg?w=200&h=1+2#x";
        let sent: String = url::form_urlencoded::byte_serialize(url.as_bytes()).collect();
        assert_eq!(
            of(&format!("adm-img://localhost/ornek?u={sent}")),
            Some(("ornek".into(), Some(url.into())))
        );
        assert_eq!(of("adm-img://localhost/"), None);
    }
}
