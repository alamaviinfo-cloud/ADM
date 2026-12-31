//! The film window: `adm-player`, a program of its own inside the app. One at a time; it ends
//! with ADM, whose end of its input closes then.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{ChildStdin, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use prism_core::manager::Core;
use prism_core::play::{Film, PlayStatus, PlayerInfo};
use serde::Deserialize;
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_notification::NotificationExt;

use crate::commands::CmdResult;

/// There is no engine yet; the main window offers it.
const MISSING: &str = "player-missing";
/// How often the window is told how the download stands.
const BEAT: Duration = Duration::from_millis(500);
/// The last place of a film arrives after another one was opened.
const LINGER: Duration = Duration::from_secs(3);

struct Window {
    /// Of several windows one after the other, which one this is.
    serial: u64,
    to: ChildStdin,
    item: String,
    /// Which of a torrent's films, by its index.
    file: Option<usize>,
    session: String,
    /// Texts and language of the page, for a film opened anew.
    page: Value,
}

static WINDOW: Mutex<Option<Window>> = Mutex::new(None);
/// The film somebody wanted to watch without a player.
static OFFER: Mutex<Option<Wanted>> = Mutex::new(None);

#[derive(Debug, Clone, serde::Serialize)]
pub struct Wanted {
    id: String,
    file: Option<usize>,
}

/// What the window says (`adm-player`, `talk.rs`).
#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Said {
    Ready,
    Place {
        session: String,
        at_ms: u64,
        length_ms: u64,
    },
    /// The film can't leave its place: it is wanted at this one.
    Anew {
        at_ms: u64,
    },
    Resume,
    Retry,
    Show,
    Closed,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn window() -> std::sync::MutexGuard<'static, Option<Window>> {
    WINDOW.lock().unwrap_or_else(|e| e.into_inner())
}

/// ADM.app/Contents/Helpers/ADM Film.app; beside the sources while developing.
fn program() -> Option<PathBuf> {
    const INSIDE: &str = "ADM Film.app/Contents/MacOS/adm-player";
    let exe = std::env::current_exe().ok()?;
    let mut places = vec![exe.parent()?.parent()?.join("Helpers")];
    if cfg!(debug_assertions) {
        places.push(PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/player"
        )));
    }
    places
        .into_iter()
        .map(|p| p.join(INSIDE))
        .find(|p| p.is_file())
}

#[tauri::command]
pub async fn player_info(core: State<'_, Core>, look: bool) -> CmdResult<PlayerInfo> {
    let mut info = core.player_info(look).await;
    info.supported &= program().is_some();
    Ok(info)
}

#[tauri::command]
pub async fn player_install(core: State<'_, Core>) -> CmdResult<String> {
    core.player_install(program()).await.map_err(|e| {
        tracing::warn!("the player wasn't installed: {e:#}");
        // The code it has, or the system's words for what went wrong.
        let code = e.to_string();
        if code.starts_with("player-") {
            code
        } else {
            format!("{e:#}")
        }
    })
}

#[tauri::command]
pub async fn player_remove(core: State<'_, Core>) -> CmdResult<()> {
    core.player_remove().await.map_err(err)
}

#[tauri::command]
pub fn player_offer_waiting() -> Option<Wanted> {
    OFFER.lock().ok()?.take()
}

/// Shows a film, whole or still coming. `page` has the texts and the language of the window.
#[tauri::command]
pub async fn watch(
    app: AppHandle,
    core: State<'_, Core>,
    id: String,
    file: Option<usize>,
    page: Value,
) -> CmdResult<()> {
    let program = program().ok_or("player-unsupported")?;
    let Some(engine) = core.player_dir() else {
        if let Ok(mut offer) = OFFER.lock() {
            *offer = Some(Wanted { id, file });
        }
        crate::windows::show_main(&app);
        let _ = app.emit("player-offer", ());
        return Err(MISSING.into());
    };
    // The same film again: its window comes to the front.
    // One whose file has gone since (downloaded again, converted) is opened anew below.
    let good = |w: &Window| {
        let state = core.play_state(&w.session);
        w.item == id && w.file == file && state.is_some_and(|s| s.status != PlayStatus::Gone)
    };
    if let Some(w) = window().as_mut().filter(|w| good(w))
        && tell(&mut w.to, &json!("front"))
    {
        return Ok(());
    }
    let film = core.play_open(&id, file).await.map_err(err)?;
    let open = opening(&film, page.clone());
    let mut now = window();
    if let Some(w) = now.as_mut()
        && hand_over(&core, w, &film, &open)
    {
        (w.item, w.file, w.page) = (id, file, page);
        return Ok(());
    }
    let started = start(&app, &program, &engine, &open);
    let (serial, to) = started.inspect_err(|_| core.play_close(&film.session))?;
    *now = Some(Window {
        serial,
        to,
        item: id,
        file,
        session: film.session,
        page,
    });
    drop(now);
    keep_told(core.inner().clone(), serial);
    Ok(())
}

/// Gives the window that is open another film, or the same at another place. Whether it listens.
fn hand_over(core: &Core, w: &mut Window, film: &Film, open: &Value) -> bool {
    // VLC leaves a film only once nothing it reads waits any more.
    core.play_cut(&w.session);
    if !tell(&mut w.to, open) {
        return false;
    }
    let old = std::mem::replace(&mut w.session, film.session.clone());
    let core = core.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(LINGER).await;
        core.play_close(&old);
    });
    true
}

/// The film of this window again, from another place.
async fn anew(core: Core, serial: u64, at_ms: u64) {
    let of = |w: &Window| (w.item.clone(), w.file, w.page.clone());
    let Some((id, file, page)) = window().as_ref().filter(|w| w.serial == serial).map(of) else {
        return;
    };
    match core.play_open(&id, file).await {
        Ok(mut film) => {
            film.at_ms = at_ms;
            let open = opening(&film, page);
            let mut now = window();
            let same = |w: &&mut Window| w.serial == serial && w.item == id && w.file == file;
            let same = now.as_mut().filter(same);
            if !same.is_some_and(|w| hand_over(&core, w, &film, &open)) {
                core.play_close(&film.session);
            }
        }
        Err(e) => tracing::warn!("the film couldn't be opened anew: {e:#}"),
    }
}

fn opening(film: &Film, mut page: Value) -> Value {
    page["title"] = json!(film.title);
    page["seekable"] = json!(film.seekable);
    json!({ "open": {
        "session": film.session,
        "url": film.url,
        "sound": film.sound,
        "title": film.title,
        "atMs": film.at_ms,
        "subtitles": film.subtitles,
        "page": page,
    }})
}

/// Whether the window still listens.
fn tell(to: &mut ChildStdin, what: &Value) -> bool {
    writeln!(to, "{what}").and_then(|()| to.flush()).is_ok()
}

fn start(
    app: &AppHandle,
    program: &PathBuf,
    engine: &PathBuf,
    open: &Value,
) -> CmdResult<(u64, ChildStdin)> {
    static SERIAL: AtomicU64 = AtomicU64::new(1);
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
    let mut child = Command::new(program)
        .arg("--engine")
        .arg(engine)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(err)?;
    let (Some(mut to), Some(from)) = (child.stdin.take(), child.stdout.take()) else {
        return Err("no pipes".into());
    };
    tell(&mut to, open);
    let app = app.clone();
    std::thread::spawn(move || {
        for line in BufReader::new(from).lines().map_while(Result::ok) {
            match serde_json::from_str(&line) {
                // It takes a moment to end; a film opened meanwhile gets a window of its own.
                Ok(Said::Closed) => _ = forget(&app, serial),
                Ok(said) => hear(&app, serial, said),
                Err(e) => tracing::warn!("the film window said {line:?}: {e}"),
            }
        }
        let ended = child.wait();
        if let Some(film) = forget(&app, serial) {
            tracing::error!("the film window fell over: {ended:?}");
            fell_over(&app, &film);
        }
    });
    Ok((serial, to))
}

/// The window is gone, and the film's address with it. Gives the film's name, once.
fn forget(app: &AppHandle, serial: u64) -> Option<String> {
    let last = window().take_if(|w| w.serial == serial)?;
    let core = app.try_state::<Core>()?;
    core.play_close(&last.session);
    Some(
        core.item(&last.item)
            .map_or_else(String::new, |i| i.file_name),
    )
}

fn hear(app: &AppHandle, serial: u64, said: Said) {
    let Some(core) = app.try_state::<Core>() else {
        return;
    };
    if let Said::Place {
        session,
        at_ms,
        length_ms,
    } = said
    {
        if let Err(e) = core.play_place(&session, at_ms, length_ms) {
            tracing::warn!("a film's place wasn't kept: {e:#}");
        }
        return;
    }
    let now = window();
    let Some(id) = now
        .as_ref()
        .filter(|w| w.serial == serial)
        .map(|w| w.item.clone())
    else {
        return;
    };
    drop(now);
    match said {
        Said::Anew { at_ms } => {
            let core = core.inner().clone();
            tauri::async_runtime::spawn(anew(core, serial, at_ms));
        }
        Said::Resume | Said::Retry => core.start_items(&[id]),
        Said::Show => {
            if let Err(e) = crate::commands::reveal(&core, app, &id) {
                tracing::warn!("the film's folder: {e}");
            }
        }
        _ => {}
    }
}

/// Tells the window how the download stands, for as long as it is open.
fn keep_told(core: Core, serial: u64) {
    tauri::async_runtime::spawn(async move {
        let mut last = Value::Null;
        loop {
            {
                let mut now = window();
                let Some(w) = now.as_mut().filter(|w| w.serial == serial) else {
                    return;
                };
                let state = json!({ "adm": core.play_state(&w.session), "of": w.session });
                if state != last {
                    let line = json!({ "adm": state["adm"] });
                    tell(&mut w.to, &line);
                    last = state;
                }
            }
            tokio::time::sleep(BEAT).await;
        }
    });
}

fn fell_over(app: &AppHandle, film: &str) {
    let notes = app
        .try_state::<Core>()
        .is_some_and(|c| c.settings().general.notifications);
    let title = crate::i18n::tr("The film window closed unexpectedly", &[]);
    if notes {
        let _ = app.notification().builder().title(title).body(film).show();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_window_says_is_understood() {
        let said = |s: &str| serde_json::from_str::<Said>(s).unwrap();
        assert_eq!(said("\"closed\""), Said::Closed);
        assert_eq!(said("\"resume\""), Said::Resume);
        assert_eq!(said(r#"{"anew":{"atMs":5}}"#), Said::Anew { at_ms: 5 });
        assert_eq!(
            said(r#"{"place":{"session":"s","atMs":5,"lengthMs":9}}"#),
            Said::Place {
                session: "s".into(),
                at_ms: 5,
                length_ms: 9
            }
        );
    }
}
