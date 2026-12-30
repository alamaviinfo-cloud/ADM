//! The second process, from ADM's side.

use std::collections::VecDeque;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use futures_util::StreamExt;
use futures_util::future::BoxFuture;
use futures_util::stream::FuturesUnordered;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::mpsc;

use crate::lock::can_lock;
use crate::proto::{FromBox, MAX_FROM, Need, Start, Stop, ToBox};

/// Requests to the internet in one call, and at the same time.
const MAX_FETCHES: usize = 20;
const MAX_AT_ONCE: usize = 4;
/// Reading the modules, and starting the process before that.
const START: Duration = Duration::from_secs(10);

/// What ADM does for the box while a call runs.
pub trait Host: Send + Sync {
    fn need(&self, need: Need) -> BoxFuture<'_, Result<Value, String>>;
    fn log(&self, text: &str);
}

/// What the box writes to.
type Out = Box<dyn AsyncRead + Send + Unpin>;

/// A running box with the code of one add-on. It ends with this value.
pub struct Sandbox {
    /// Ends with this value.
    child: Option<Child>,
    /// Lines are written by a task of their own: the box may be writing itself, and reads only
    /// after that.
    to: mpsc::UnboundedSender<ToBox>,
    from: BufReader<Out>,
    /// The line that is arriving.
    line: Vec<u8>,
    exports: Vec<String>,
    /// What the code said while it was read.
    early: Vec<String>,
    /// Whether it waits for a call. A call that was left in the middle never sets it again.
    alive: bool,
}

impl Sandbox {
    /// Starts `exe` as a box and gives it the code. The process gets nothing of ADM's
    /// environment.
    pub async fn start(exe: &Path, args: &[&str], start: Start) -> Result<Sandbox, Stop> {
        let mut child = Command::new(exe)
            .args(args)
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|_| Stop::Gone)?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(Stop::Gone);
        };
        Sandbox::over(stdin, Box::new(stdout), Some(child), start).await
    }

    /// The same on a thread of this process, without a lock.
    #[cfg(feature = "here")]
    pub async fn here(start: Start) -> Result<Sandbox, Stop> {
        use crate::{child::Lines, engine};
        let (own, box_) = tokio::io::duplex(64 * 1024);
        let (from, to) = tokio::io::split(box_);
        let rt = tokio::runtime::Handle::current();
        std::thread::spawn(move || {
            let from = tokio_util::io::SyncIoBridge::new_with_handle(from, rt.clone());
            let to = tokio_util::io::SyncIoBridge::new_with_handle(to, rt);
            let from = std::io::BufReader::new(from);
            engine::serve(Lines { from, to }, engine::Limits::default(), true);
        });
        let (from, to) = tokio::io::split(own);
        Sandbox::over(to, Box::new(from), None, start).await
    }

    async fn over(
        mut stdin: impl AsyncWrite + Send + Unpin + 'static,
        stdout: Out,
        child: Option<Child>,
        start: Start,
    ) -> Result<Sandbox, Stop> {
        let (to, mut lines) = mpsc::unbounded_channel::<ToBox>();
        tokio::spawn(async move {
            while let Some(m) = lines.recv().await {
                let Ok(mut line) = serde_json::to_vec(&m) else {
                    break;
                };
                line.push(b'\n');
                if stdin.write_all(&line).await.is_err() {
                    break;
                }
            }
        });
        let mut s = Sandbox {
            child,
            to,
            from: BufReader::new(stdout),
            line: Vec::new(),
            exports: Vec::new(),
            early: Vec::new(),
            alive: false,
        };
        s.say(ToBox::Load(start))?;
        let ready = async {
            loop {
                match read(&mut s.from, &mut s.line).await? {
                    // Where there is a lock, it must be on.
                    FromBox::Ready { locked, exports } if locked || !can_lock() => {
                        break Ok(exports);
                    }
                    FromBox::Log { text } => s.early.push(text),
                    FromBox::Failed { stop } => break Err(stop),
                    _ => break Err(Stop::Gone),
                }
            }
        };
        s.exports = tokio::time::timeout(START, ready)
            .await
            .unwrap_or(Err(Stop::Slow))?;
        s.alive = true;
        Ok(s)
    }

    /// The names of the add-on's functions.
    pub fn exports(&self) -> &[String] {
        &self.exports
    }

    /// Calls one of them. After a limit was hit, or when this future is dropped before its end,
    /// the box is of no use any more: see [`Sandbox::is_alive`].
    pub async fn call(
        &mut self,
        name: &str,
        args: Vec<Value>,
        host: &dyn Host,
        within: Duration,
    ) -> Result<Value, Stop> {
        if !std::mem::take(&mut self.alive) {
            return Err(Stop::Gone);
        }
        for text in self.early.drain(..) {
            host.log(&text);
        }
        let name = name.to_string();
        self.say(ToBox::Call { name, args })?;
        let result = tokio::time::timeout(within, self.attend(host))
            .await
            .unwrap_or(Err(Stop::Slow));
        self.alive = matches!(result, Ok(_) | Err(Stop::Thrown { .. }));
        if !self.alive
            && let Some(child) = &mut self.child
        {
            let _ = child.start_kill();
        }
        result
    }

    /// Whether it can be called. It may have been ended from outside while it rested.
    pub fn is_alive(&mut self) -> bool {
        self.alive
            && self
                .child
                .as_mut()
                .is_none_or(|c| matches!(c.try_wait(), Ok(None)))
    }

    pub fn pid(&self) -> Option<u32> {
        self.child.as_ref()?.id()
    }

    fn say(&self, m: ToBox) -> Result<(), Stop> {
        self.to.send(m).map_err(|_| Stop::Gone)
    }

    /// Does what the code asks for until its result comes.
    async fn attend(&mut self, host: &dyn Host) -> Result<Value, Stop> {
        let mut fetches = 0;
        let mut now = 0;
        let mut later = VecDeque::new();
        let mut open = FuturesUnordered::new();
        let begin = |id: u32, need: Need| async move {
            let is_fetch = matches!(need, Need::Fetch { .. });
            (id, is_fetch, host.need(need).await)
        };
        loop {
            tokio::select! {
                m = read(&mut self.from, &mut self.line) => match m? {
                    FromBox::Done { value } => return Ok(value),
                    FromBox::Failed { stop } => return Err(stop),
                    FromBox::Log { text } => host.log(&text),
                    FromBox::Ready { .. } => return Err(Stop::Gone),
                    FromBox::Need { id, need } => {
                        if !matches!(need, Need::Fetch { .. }) {
                            open.push(begin(id, need));
                            continue;
                        }
                        fetches += 1;
                        if fetches > MAX_FETCHES {
                            let error = Some("too many requests: 20 in one call".to_string());
                            self.say(ToBox::Answer { id, ok: None, error })?;
                        } else if now < MAX_AT_ONCE {
                            now += 1;
                            open.push(begin(id, need));
                        } else {
                            later.push_back((id, need));
                        }
                    }
                },
                Some((id, was_fetch, answer)) = open.next() => {
                    let (ok, error) = match answer {
                        Ok(v) => (Some(v), None),
                        Err(e) => (None, Some(e)),
                    };
                    self.say(ToBox::Answer { id, ok, error })?;
                    if was_fetch {
                        match later.pop_front() {
                            Some((id, need)) => open.push(begin(id, need)),
                            None => now -= 1,
                        }
                    }
                }
            }
        }
    }
}

/// The next line. Dropped in the middle, it goes on from there the next time.
async fn read(from: &mut BufReader<Out>, line: &mut Vec<u8>) -> Result<FromBox, Stop> {
    let left = MAX_FROM - line.len().min(MAX_FROM);
    let mut from = from.take(left as u64);
    from.read_until(b'\n', line).await.map_err(|_| Stop::Gone)?;
    let whole = std::mem::take(line);
    if whole.last() != Some(&b'\n') {
        return Err(Stop::Gone);
    }
    serde_json::from_slice(&whole).map_err(|_| Stop::Gone)
}
