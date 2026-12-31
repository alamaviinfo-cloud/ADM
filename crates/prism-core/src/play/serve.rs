//! The local address of a film. Only the film window knows it: 256 random bits, on this computer
//! only, one film, good until the window is closed. `/<key>/0/<name>` is the film, `/<key>/1/<name>`
//! its sound when that is a file of its own; a stream has lists, `/<key>/film.m3u8`, and segments,
//! `/<key>/<track>/<number>.seg`.

use std::collections::BTreeSet;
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
use parking_lot::Mutex;

use super::files::{Part, There};
use super::length::{self, Look};
use super::stream::Segment;
use super::{Reads, SOON_THERE, Session};
use crate::manager::Core;

/// Read and sent at once.
const PIECE: u64 = 256 * 1024;
/// How often a waiting request looks around when nothing told it to.
const LOOK: Duration = Duration::from_millis(250);
/// After this long another connection is asked to help; then again as often.
const HUNGRY: Duration = Duration::from_millis(700);
/// The header is in here, if it is at the beginning.
const HEAD: u64 = 256 * 1024;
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
            .route("/{key}/{list}", get(list))
            .route("/{key}/{part}/{name}", get(film))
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

type Shared = State<std::sync::Weak<crate::manager::Inner>>;

/// The core and the film with this key, while its window is open.
fn open_film(core: Shared, key: &str) -> Option<(Core, Arc<Session>)> {
    let core = Core(core.0.upgrade()?);
    let session = core.play_session(key)?;
    (!session.closed.is_cancelled()).then_some((core, session))
}

async fn list(core: Shared, Path((key, list)): Path<(String, String)>) -> Response {
    let film = open_film(core, &key).map(|(_, s)| s);
    let list = film.and_then(|s| match &s.reads {
        Reads::Stream(stream) => stream.list(&list),
        Reads::Files(_) => None,
    });
    let sort = [(header::CONTENT_TYPE, "application/vnd.apple.mpegurl")];
    list.map_or_else(
        || StatusCode::NOT_FOUND.into_response(),
        |l| (sort, l).into_response(),
    )
}

async fn film(
    core: Shared,
    Path((key, part, name)): Path<(String, String, String)>,
    method: Method,
    headers: HeaderMap,
) -> Response {
    let nothing = || StatusCode::NOT_FOUND.into_response();
    let (Some((core, session)), Ok(part)) = (open_film(core, &key), part.parse::<usize>()) else {
        return nothing();
    };
    if let Reads::Stream(stream) = &session.reads {
        let number = name.strip_suffix(".seg").and_then(|n| n.parse().ok());
        return match number.filter(|n| stream.has(part, *n)) {
            Some(n) => segment(core, &session, (part, n)).await,
            None => nothing(),
        };
    }
    if part >= session.reads.parts().len() {
        return nothing();
    }
    let turn = Turn::new(&session, part);
    let size = core.play_size(&session.item, turn.part());
    let asked = headers.get(header::RANGE).and_then(|r| r.to_str().ok());
    let range = match (asked, size) {
        (Some(r), Some(size)) => match read_range(r, size) {
            Some(r) => Some(r),
            None => return out_of_range(size),
        },
        _ => None,
    };
    let (from, to) = range.unwrap_or((0, size.unwrap_or(u64::MAX)));
    if from > 0 && core.play_out_of_reach(&session.item, turn.part(), from, SOON_THERE) {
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
        Body::from_stream(bytes(core, turn, from, to))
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

/// One request for one of the film's files, or for a stream's segment, for as long as it is
/// answered.
struct Turn(Arc<Session>, usize, u64);

impl Turn {
    fn new(session: &Arc<Session>, part: usize) -> Self {
        let mut turn = Self(session.clone(), part, 0);
        let mut all = turn.all().lock();
        let own = all.last().map_or(0, |t| t + 1);
        all.insert(own);
        drop(all);
        turn.2 = own;
        turn
    }

    /// Two files have places of their own; a stream has one, whatever the track.
    fn all(&self) -> &Mutex<BTreeSet<u64>> {
        match &self.0.reads {
            Reads::Files(parts) => &parts[self.1].turns,
            Reads::Stream(stream) => &stream.turns,
        }
    }

    fn part(&self) -> &Part {
        &self.0.reads.parts()[self.1]
    }

    fn leads(&self) -> bool {
        self.all().lock().last() == Some(&self.2)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.all().lock().remove(&self.2);
    }
}

/// A stream's segment. Its size is only known once it is there, so the answer begins then.
async fn segment(core: Core, session: &Arc<Session>, at: (usize, usize)) -> Response {
    let turn = Turn::new(session, at.0);
    let mut waits = Waits(session, false);
    // A download that was started again hasn't heard of the place yet.
    let mut told = None;
    loop {
        if session.closed.is_cancelled() {
            return StatusCode::NOT_FOUND.into_response();
        }
        let run = core.play_run(&session.item);
        let leads = turn.leads();
        let tell = leads && told != run;
        let (own, of) = (core.clone(), session.clone());
        let look = move || match &of.reads {
            Reads::Stream(stream) => own.play_segment(&of.item, stream, at, leads, tell),
            Reads::Files(_) => Ok(Segment::Gone),
        };
        let now = tokio::task::spawn_blocking(look).await;
        // Closed just now: nobody would take the place back.
        if session.closed.is_cancelled() {
            core.play_leave(session);
            return StatusCode::NOT_FOUND.into_response();
        }
        let coming = match now.unwrap_or_else(|e| Err(e.into())) {
            Ok(Segment::There(data)) => {
                let head = [
                    (header::CONTENT_TYPE, "application/octet-stream"),
                    (header::CACHE_CONTROL, "no-store"),
                ];
                return (head, data).into_response();
            }
            Ok(Segment::Coming(h)) => {
                // Before its list is read it can't be told anything.
                if tell && h.stream_changed().is_some() {
                    told = run;
                }
                Some(h)
            }
            Ok(Segment::Resting) => None,
            Ok(Segment::Gone) => return StatusCode::NOT_FOUND.into_response(),
            Err(e) => {
                tracing::warn!("a segment can't be read: {e}");
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            }
        };
        waits.set(true);
        look_again(session, coming.and_then(|h| h.stream_changed())).await;
    }
}

/// Until something was written, the film is closed, or it is time to look anyway.
async fn look_again(session: &Session, mut changed: Option<tokio::sync::watch::Receiver<u64>>) {
    let news = async {
        let heard = match &mut changed {
            Some(c) => c.changed().await.is_ok(),
            None => false,
        };
        if !heard {
            std::future::pending::<()>().await;
        }
    };
    tokio::select! {
        () = news => {}
        () = tokio::time::sleep(LOOK) => {}
        () = session.closed.cancelled() => {}
    }
}

/// The film's bytes from `from` to `to`, each as soon as it is there.
fn bytes(
    core: Core,
    turn: Turn,
    from: u64,
    to: u64,
) -> impl futures_util::Stream<Item = std::io::Result<Bytes>> {
    futures_util::stream::unfold(
        Some((core, turn, from, None::<u64>)),
        move |now| async move {
            let (core, turn, at, told) = now?;
            if at >= to {
                return None;
            }
            if at < HEAD && turn.part().length.get().is_none() {
                look_at_the_header(&core, &turn).await;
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

/// Finds out whether the film's header leaves its length out ([`length`]), as soon as enough of
/// it is there.
async fn look_at_the_header(core: &Core, turn: &Turn) {
    let mut head = Vec::new();
    let found = loop {
        let more = match length::look(&head) {
            Look::Need(more) => more,
            Look::Fine => break None,
            Look::Missing(length) => break Some(length),
        };
        match piece(core, turn, head.len() as u64, more, None).await {
            Ok((data, _)) if !data.is_empty() => head.extend(data),
            // A short file, or nothing comes: the reader hears of it by itself.
            Ok(_) => break None,
            Err(_) => return,
        }
    };
    let _ = turn.part().length.set(found);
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
        let handle = match core.play_there(&session.item, turn.part(), at) {
            There::Bytes(n) => {
                if leads && told.is_none_or(|t| at < t || at - t >= TELL) {
                    told = Some(at);
                    core.play_tell(&session.item, turn.part(), Some(at));
                }
                let (session, part) = (session.clone(), turn.1);
                let n = n.min(PIECE).min(to - at) as usize;
                let read = move || session.reads.parts()[part].read(at, n);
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
                    h.watch(at, hungry);
                    told = Some(at);
                    // Closed just now: nobody would take it back.
                    if session.closed.is_cancelled() {
                        core.play_leave(session);
                    }
                }
                if hungry {
                    since = Instant::now();
                }
                if h.waits(Some(at)) {
                    core.play_let_first(&session.item, session.reads.parts(), turn.1);
                }
            }
            changed = h.changed();
        }
        look_again(session, changed).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn after_a_short_request_the_long_one_leads_again() {
        let session = Arc::new(Session {
            item: "1".into(),
            place: "1".into(),
            closed: Default::default(),
            waiting: Default::default(),
            reads: Reads::Files(
                [0, 1]
                    .map(|_| Part::of(tempfile::tempfile().unwrap()))
                    .into(),
            ),
        });
        let film = Turn::new(&session, 0);
        assert!(film.leads());
        let index = Turn::new(&session, 0);
        // The sound has a place of its own.
        let sound = Turn::new(&session, 1);
        assert!(index.leads() && !film.leads() && sound.leads());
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
