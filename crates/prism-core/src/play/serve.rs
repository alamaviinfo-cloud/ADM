//! The local address of a film. Only the film window knows it: 256 random bits, on this computer
//! only, one file, good until the window is closed.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use anyhow::Result;
use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;

use super::{Session, There};
use crate::manager::Core;

/// Read and sent at once.
const PIECE: u64 = 256 * 1024;
/// How often a waiting request looks around when nothing told it to.
const LOOK: Duration = Duration::from_millis(250);
/// After this long another connection is asked to help; then again as often.
const HUNGRY: Duration = Duration::from_millis(700);
/// How far the reader goes before the download is told where it is.
const TELL: u64 = 2 * 1024 * 1024;

impl Core {
    /// The port films are served on; the server starts with the first one.
    pub(super) async fn play_port(&self) -> Result<u16> {
        let mut port = self.0.play.port.lock().await;
        if let Some(p) = *port {
            return Ok(p);
        }
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
        let own = listener.local_addr()?.port();
        // Not a whole core: it would keep itself alive.
        let app = Router::new()
            .route("/{key}/{name}", get(film))
            .with_state(Arc::downgrade(&self.0));
        tokio::spawn(async move {
            if let Err(e) = axum::serve(listener, app).await {
                tracing::error!("the films' server stopped: {e}");
            }
        });
        *port = Some(own);
        Ok(own)
    }
}

async fn film(
    State(core): State<std::sync::Weak<crate::manager::Inner>>,
    Path((key, _name)): Path<(String, String)>,
    method: Method,
    headers: HeaderMap,
) -> Response {
    let Some(core) = core.upgrade().map(Core) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(session) = core.play_session(&key) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let size = core.play_size(&session);
    let asked = headers.get(header::RANGE).and_then(|r| r.to_str().ok());
    let range = match (asked, size) {
        (Some(r), Some(size)) => match read_range(r, size) {
            Some(r) => Some(r),
            None => return out_of_range(size),
        },
        _ => None,
    };
    let (from, to) = range.unwrap_or((0, size.unwrap_or(u64::MAX)));
    if from > 0 && core.play_out_of_reach(&session, from) {
        return out_of_range(size.unwrap_or(0));
    }
    let mut answer = Response::builder()
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(header::CACHE_CONTROL, "no-store");
    if let Some(size) = size {
        answer = answer
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CONTENT_LENGTH, to - from);
        if range.is_some() {
            let part = format!("bytes {from}-{}/{size}", to - 1);
            answer = answer
                .status(StatusCode::PARTIAL_CONTENT)
                .header(header::CONTENT_RANGE, part);
        }
    }
    let body = if method == Method::HEAD {
        Body::empty()
    } else {
        Body::from_stream(bytes(core, session, from, to))
    };
    answer
        .body(body)
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn out_of_range(size: u64) -> Response {
    let all = format!("bytes */{size}");
    (
        StatusCode::RANGE_NOT_SATISFIABLE,
        [(header::CONTENT_RANGE, all)],
    )
        .into_response()
}

/// `bytes=a-b`, `bytes=a-` and `bytes=-n`, as `[from, to)`.
fn read_range(asked: &str, size: u64) -> Option<(u64, u64)> {
    let (from, to) = asked.trim().strip_prefix("bytes=")?.split_once('-')?;
    let (from, to) = match (from.trim(), to.trim()) {
        ("", last) => (size.saturating_sub(last.parse().ok()?), size),
        (from, "") => (from.parse().ok()?, size),
        (from, to) => (
            from.parse().ok()?,
            to.parse::<u64>().ok()?.saturating_add(1),
        ),
    };
    let to = to.min(size);
    (from < to).then_some((from, to))
}

/// Counts a request that waits, for as long as it does.
struct Waits<'a>(&'a Session, bool);

impl Waits<'_> {
    fn set(&mut self, on: bool) {
        match (self.1, on) {
            (false, true) => _ = self.0.waiting.fetch_add(1, Ordering::Relaxed),
            (true, false) => _ = self.0.waiting.fetch_sub(1, Ordering::Relaxed),
            _ => {}
        }
        self.1 = on;
    }
}

impl Drop for Waits<'_> {
    fn drop(&mut self) {
        self.set(false);
    }
}

/// One request, for as long as it is answered.
struct Turn(Arc<Session>, u64);

impl Turn {
    fn new(session: &Arc<Session>) -> Self {
        let mut all = session.turns.lock();
        let own = all.last().map_or(0, |t| t + 1);
        all.insert(own);
        Self(session.clone(), own)
    }

    fn leads(&self) -> bool {
        self.0.turns.lock().last() == Some(&self.1)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.0.turns.lock().remove(&self.1);
    }
}

/// The film's bytes from `from` to `to`, each as soon as it is there.
fn bytes(
    core: Core,
    session: Arc<Session>,
    from: u64,
    to: u64,
) -> impl futures_util::Stream<Item = std::io::Result<Bytes>> {
    let turn = Turn::new(&session);
    futures_util::stream::unfold(
        Some((core, turn, from, None::<u64>)),
        move |now| async move {
            let (core, turn, at, told) = now?;
            if at >= to {
                return None;
            }
            match piece(&core, &turn, at, to, told).await {
                Ok((data, told)) if !data.is_empty() => {
                    let next = at + data.len() as u64;
                    Some((Ok(Bytes::from(data)), Some((core, turn, next, told))))
                }
                Ok(_) => None,
                // Cut off in the middle, so that the reader knows it isn't the end.
                Err(e) => Some((Err(e), None)),
            }
        },
    )
}

async fn piece(
    core: &Core,
    turn: &Turn,
    at: u64,
    to: u64,
    mut told: Option<u64>,
) -> std::io::Result<(Vec<u8>, Option<u64>)> {
    let session = &turn.0;
    let mut waits = Waits(session, false);
    let mut since = Instant::now();
    loop {
        if session.closed.is_cancelled() {
            return Err(std::io::ErrorKind::ConnectionAborted.into());
        }
        // Of two requests only the newer one is where the film is.
        let leads = turn.leads();
        let handle = match core.play_there(session, at) {
            There::Bytes(n) => {
                if leads && told.is_none_or(|t| at < t || at - t >= TELL) {
                    told = Some(at);
                    core.play_tell(session, at);
                }
                let (session, n) = (session.clone(), n.min(PIECE).min(to - at));
                let read = move || session.read(at, n as usize);
                let data = tokio::task::spawn_blocking(read).await??;
                return Ok((data, told));
            }
            There::End => return Ok((Vec::new(), told)),
            There::Gone => return Err(std::io::ErrorKind::NotFound.into()),
            There::Coming(h) => Some(h),
            There::Resting => None,
        };
        waits.set(true);
        let mut changed = None;
        if let Some(h) = &handle {
            if leads {
                let hungry = since.elapsed() >= HUNGRY;
                if hungry || told != Some(at) {
                    h.watch(Some(at), hungry);
                    told = Some(at);
                    // Closed just now: nobody would take it back.
                    if session.closed.is_cancelled() {
                        h.watch(None, false);
                    }
                }
                if hungry {
                    since = Instant::now();
                }
            }
            changed = h.written_changed();
        }
        let news = async {
            match &mut changed {
                Some(c) => _ = c.changed().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = news => {}
            () = tokio::time::sleep(LOOK) => {}
            () = session.closed.cancelled() => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn after_a_short_request_the_long_one_leads_again() {
        let session = Arc::new(Session {
            item: "1".into(),
            file: tempfile::tempfile().unwrap(),
            closed: Default::default(),
            turns: Default::default(),
            waiting: Default::default(),
            whole: Default::default(),
        });
        let film = Turn::new(&session);
        assert!(film.leads());
        let index = Turn::new(&session);
        assert!(index.leads() && !film.leads());
        drop(index);
        assert!(film.leads());
    }

    #[test]
    fn ranges_are_read() {
        for (asked, is) in [
            ("bytes=0-", Some((0, 100))),
            ("bytes=10-19", Some((10, 20))),
            ("bytes=90-500", Some((90, 100))),
            ("bytes=-30", Some((70, 100))),
            ("bytes=-500", Some((0, 100))),
            ("bytes=100-", None),
            ("bytes=20-10", None),
            ("bytes=-0", None),
            ("bytes=x-", None),
            ("items=0-", None),
        ] {
            assert_eq!(read_range(asked, 100), is, "{asked}");
        }
    }
}
