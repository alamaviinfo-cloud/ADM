//! Running the code of an add-on: its box, and what ADM does for it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail, ensure};
use futures_util::future::BoxFuture;
use parking_lot::Mutex;
use prism_addon_box::proto::{Need, Start, Stop};
use prism_addon_box::sandbox::{Host, Sandbox};
use reqwest::Method;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use url::Url;

use super::net::{self, Ask};
use super::package::Body;
use super::{BAD, FAILED, OFF, SLOW, STOPPED, STORE, SYSTEM, refusal, write_whole};
use crate::hub::SILENT;
use crate::manager::Core;

/// How long one call may take in all.
const CALL: Duration = Duration::from_secs(30);
/// A box without a call for so long is closed.
const IDLE: Duration = Duration::from_secs(60);
const MAX_ANSWER: usize = 16 * 1024 * 1024;
const MAX_STORE: usize = 1024 * 1024;

/// The box of one add-on, and the calls that use it or wait for it.
#[derive(Default)]
pub(super) struct Live {
    open: tokio::sync::Mutex<Option<Open>>,
    /// With the names of the functions they call.
    calls: Mutex<Vec<(String, CancellationToken)>>,
    /// Counts the calls, to see whether the box was used lately.
    used: AtomicU64,
}

struct Open {
    sandbox: Sandbox,
    /// Which code it has, and the language it was told.
    sha256: String,
    lang: String,
    settings: BTreeMap<String, Value>,
}

impl Live {
    pub fn runs(&self) -> bool {
        // One that is taken is working.
        self.open.try_lock().map_or(true, |o| o.is_some())
    }

    pub fn stop_calls(&self) {
        for (_, c) in self.calls.lock().drain(..) {
            c.cancel();
        }
    }

    fn begin(&self, name: &str, newest: bool) -> CancellationToken {
        // Discover and the page of the add-on don't take each other's place.
        let other = if name == "screen" { "search" } else { "screen" };
        let own = CancellationToken::new();
        let mut calls = self.calls.lock();
        if newest {
            for (_, c) in calls.iter().filter(|(n, _)| n != other) {
                c.cancel();
            }
        }
        calls.retain(|(_, c)| !c.is_cancelled());
        calls.push((name.into(), own.clone()));
        own
    }
}

impl Core {
    /// Calls a function of an add-on. With `newest`, whatever it is doing is left for this.
    pub(crate) async fn addon_call(
        &self,
        id: &str,
        name: &str,
        args: Vec<Value>,
        newest: bool,
    ) -> Result<Value> {
        let live = {
            let mut st = self.0.addons.state.lock();
            if !st.find(id).is_some_and(|i| i.record.on) {
                bail!(OFF);
            }
            st.live.entry(id.into()).or_default().clone()
        };
        let own = live.begin(name, newest);
        // Marks this call as over, however it ends.
        let _over = own.clone().drop_guard();
        let result = tokio::select! {
            biased;
            () = own.cancelled() => bail!(STOPPED),
            r = self.addon_run(&live, &own, id, name, args) => r,
        };
        self.addon_ended(id, result.as_ref().err());
        // The window shows it.
        result.map_err(|e| self.0.addons.for_people(id, e))
    }

    async fn addon_run(
        &self,
        live: &Arc<Live>,
        own: &CancellationToken,
        id: &str,
        name: &str,
        args: Vec<Value>,
    ) -> Result<Value> {
        let package = self.addon_package(id)?;
        let Body::Code(modules) = &package.body else {
            bail!("{BAD}: it has no code");
        };
        let lang = self.0.addons.lang.lock().clone();
        let settings = {
            let mut st = self.0.addons.state.lock();
            st.find(id).context(OFF)?.record.chosen()
        };
        let mut open = live.open.lock().await;
        let fits = |o: &mut Open| {
            let as_it_was = o.sha256 == package.sha256 && o.lang == lang && o.settings == settings;
            as_it_was && o.sandbox.is_alive()
        };
        if !open.as_mut().is_some_and(fits) {
            *open = None;
            let start = Start {
                modules: modules.clone(),
                lang: lang.clone(),
                settings: settings.clone(),
            };
            let sandbox = open_box(start).await;
            *open = Some(Open {
                sandbox: sandbox.map_err(error)?,
                sha256: package.sha256.clone(),
                lang,
                settings,
            });
        }
        let sandbox = &mut open.as_mut().expect("opened above").sandbox;
        let host = Own {
            core: self,
            id,
            hosts: &package.manifest.hosts,
            refused: Mutex::default(),
            kept: Default::default(),
        };
        let result = sandbox.call(name, args, &host, CALL).await;
        // Before the box is free: the next call reads it again.
        host.keep(own).await;
        if !sandbox.is_alive() {
            *open = None;
        }
        drop(open);
        self.close_when_idle(live);
        let empty = |v: &Value| v.is_null() || v.as_array().is_some_and(Vec::is_empty);
        match (result, host.refused.into_inner()) {
            // It is the site that said no, whatever the add-on made of it.
            (Err(Stop::Thrown { .. }), Some(no)) => bail!(no),
            (Ok(v), Some(no)) if empty(&v) => bail!(no),
            (r, _) => r.map_err(error),
        }
    }

    fn close_when_idle(&self, live: &Arc<Live>) {
        let mine = live.used.fetch_add(1, Ordering::SeqCst) + 1;
        let live = Arc::downgrade(live);
        tokio::spawn(async move {
            tokio::time::sleep(IDLE).await;
            if let Some(live) = live.upgrade()
                && live.used.load(Ordering::SeqCst) == mine
                && let Ok(mut open) = live.open.try_lock()
            {
                *open = None;
            }
        });
    }
}

#[cfg(not(test))]
async fn open_box(start: Start) -> Result<Sandbox, Stop> {
    // ADM itself becomes the box, see `child::main`.
    let exe = std::env::current_exe().map_err(|_| Stop::Gone)?;
    Sandbox::start(&exe, &[prism_addon_box::child::FLAG], start).await
}

#[cfg(test)]
async fn open_box(start: Start) -> Result<Sandbox, Stop> {
    Sandbox::here(start).await
}

/// A limit that was hit; which one is only told in the log.
#[derive(Debug)]
pub(super) struct Limit(&'static str, pub &'static str);

impl std::fmt::Display for Limit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for Limit {}

fn error(stop: Stop) -> anyhow::Error {
    match stop {
        // A refusal of ADM's that the code let through.
        Stop::Thrown { message, .. }
            if ["addon-", "source-"].iter().any(|p| message.starts_with(p)) =>
        {
            anyhow!(message)
        }
        Stop::Thrown { message, at } if at.is_empty() => anyhow!("{FAILED}: {message}"),
        Stop::Thrown { message, at } => anyhow!("{FAILED}: {message} ({at})"),
        Stop::Slow => Limit(SLOW, "more than 2 seconds of work, or 30 seconds in all").into(),
        Stop::Memory => Limit(STOPPED, "more than 64 MB of memory").into(),
        Stop::NoLock => anyhow!(SYSTEM),
        Stop::Gone => anyhow!(STOPPED),
    }
}

/// What ADM does for one call of one add-on.
struct Own<'a> {
    core: &'a Core,
    id: &'a str,
    hosts: &'a [String],
    /// The last "no" of a site in this call.
    refused: Mutex<Option<&'static str>>,
    /// What it has stored, once it asked for some of it.
    kept: tokio::sync::Mutex<Option<Kept>>,
}

/// The store of an add-on while a call runs. It goes to the disk once, at the end of the call; one
/// that is left for a newer search changes nothing.
struct Kept {
    all: BTreeMap<String, Value>,
    /// How much it is as text.
    size: usize,
    changed: bool,
}

/// How much one entry is as text, with its colon and comma.
fn weight(key: &str, value: &Value) -> usize {
    json!(key).to_string().len() + value.to_string().len() + 2
}

impl Kept {
    fn read(path: &Path) -> Kept {
        let text = std::fs::read(path).unwrap_or_default();
        let all: BTreeMap<String, Value> = serde_json::from_slice(&text).unwrap_or_default();
        Kept {
            size: all.iter().map(|(k, v)| weight(k, v)).sum(),
            all,
            changed: false,
        }
    }

    fn set(&mut self, key: String, value: Value) -> Result<()> {
        let old = self.all.get(&key).map_or(0, |v| weight(&key, v));
        let size = self.size - old + weight(&key, &value);
        ensure!(size <= MAX_STORE, "adm.store keeps 1 MB at most");
        self.size = size;
        self.changed = true;
        self.all.insert(key, value);
        Ok(())
    }

    fn remove(&mut self, key: &str) {
        if let Some(v) = self.all.remove(key) {
            self.size -= weight(key, &v);
            self.changed = true;
        }
    }
}

impl Host for Own<'_> {
    fn need(&self, need: Need) -> BoxFuture<'_, Result<Value, String>> {
        Box::pin(async move {
            let done = match need {
                Need::Fetch {
                    method,
                    url,
                    headers,
                    body,
                } => self.fetch(&method, &url, headers, body).await,
                Need::StoreGet { key } => {
                    let get = |s: &mut Kept| Ok(s.all.get(&key).cloned().unwrap_or_default());
                    self.store(get).await
                }
                Need::StoreSet { key, value } => {
                    let set = |s: &mut Kept| s.set(key, value).map(|()| Value::Null);
                    self.store(set).await
                }
                Need::StoreRemove { key } => {
                    let remove = |s: &mut Kept| {
                        s.remove(&key);
                        Ok(Value::Null)
                    };
                    self.store(remove).await
                }
            };
            done.map_err(|e| e.to_string())
        })
    }

    fn log(&self, text: &str) {
        self.core.0.addons.note(self.id, "log", text.into());
    }
}

impl Own<'_> {
    async fn fetch(
        &self,
        method: &str,
        url: &str,
        headers: BTreeMap<String, String>,
        body: Option<String>,
    ) -> Result<Value> {
        let post = method == "POST";
        let ask = Ask {
            method: if post { Method::POST } else { Method::GET },
            url: Url::parse(url).map_err(|_| anyhow!("not an address: {url}"))?,
            headers: headers.into_iter().collect(),
            body: body.filter(|_| post).map(String::into_bytes),
            max: MAX_ANSWER,
        };
        let reply = self.core.addon_ask(self.id, self.hosts, ask).await?;
        if let Some(no) = refusal(reply.status) {
            *self.refused.lock() = Some(no);
        }
        let (reply, body) = tokio::task::spawn_blocking(move || {
            let body = net::text(&reply);
            (reply, body)
        })
        .await
        .map_err(|_| anyhow!(SILENT))?;
        Ok(json!({
            "status": reply.status,
            "url": reply.url.map(String::from).unwrap_or_default(),
            "headers": reply.headers,
            "body": body,
        }))
    }

    fn store_file(&self) -> PathBuf {
        self.core.0.addons.dir.join(self.id).join(STORE)
    }

    /// Does something with what the add-on has stored.
    async fn store(&self, work: impl FnOnce(&mut Kept) -> Result<Value>) -> Result<Value> {
        let mut kept = self.kept.lock().await;
        let kept = match &mut *kept {
            Some(k) => k,
            none => {
                let (core, path) = (self.core.clone(), self.store_file());
                let read = move || {
                    let _one = core.0.addons.store.lock();
                    Kept::read(&path)
                };
                none.insert(tokio::task::spawn_blocking(read).await?)
            }
        };
        work(kept)
    }

    /// Writes the store if this call changed it, unless the add-on was ended meanwhile: then it
    /// may be another one's by now.
    async fn keep(&self, own: &CancellationToken) {
        let kept = self.kept.lock().await.take();
        let Some(kept) = kept.filter(|k| k.changed) else {
            return;
        };
        let (core, path, own) = (self.core.clone(), self.store_file(), own.clone());
        let write = move || {
            let _one = core.0.addons.store.lock();
            if own.is_cancelled() {
                return Ok(());
            }
            write_whole(&path, &serde_json::to_vec(&kept.all)?, false)
        };
        let done = tokio::task::spawn_blocking(write).await;
        if let Err(e) = done.map_err(Into::into).flatten() {
            let addons = &self.core.0.addons;
            addons.note(self.id, "error", format!("adm.store: {e}"));
        }
    }
}

pub(super) fn size(bytes: usize) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{} KB", bytes / 1024),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}
