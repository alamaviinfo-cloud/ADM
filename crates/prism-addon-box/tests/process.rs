//! The box as a process of its own.

use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use futures_util::future::BoxFuture;
use prism_addon_box::proto::{Need, Start, Stop};
use prism_addon_box::sandbox::{Host, Sandbox};
use serde_json::{Value, json};

const EXE: &str = env!("CARGO_BIN_EXE_addon-box");
const LONG: Duration = Duration::from_secs(20);

#[derive(Default)]
struct Made {
    /// How long each answer takes; none ever comes without it.
    wait: Option<Duration>,
    size: usize,
    now: AtomicUsize,
    most: AtomicUsize,
    all: AtomicUsize,
    logs: Mutex<Vec<String>>,
}

impl Host for Made {
    fn need(&self, need: Need) -> BoxFuture<'_, Result<Value, String>> {
        Box::pin(async move {
            let Need::Fetch { url, .. } = need else {
                return Ok(json!("kept"));
            };
            self.all.fetch_add(1, Ordering::SeqCst);
            self.most.fetch_max(
                self.now.fetch_add(1, Ordering::SeqCst) + 1,
                Ordering::SeqCst,
            );
            match self.wait {
                Some(w) => tokio::time::sleep(w).await,
                None => std::future::pending().await,
            }
            self.now.fetch_sub(1, Ordering::SeqCst);
            let body = if self.size > 0 {
                "x".repeat(self.size)
            } else {
                url
            };
            Ok(json!({"status": 200, "url": "", "headers": {}, "body": body}))
        })
    }
    fn log(&self, text: &str) {
        self.logs.lock().unwrap().push(text.into());
    }
}

fn quick() -> Made {
    Made {
        wait: Some(Duration::from_millis(20)),
        ..Default::default()
    }
}

fn with(code: &str) -> Start {
    Start {
        modules: [("main.js".to_string(), code.to_string())].into(),
        lang: "tr".into(),
        ..Default::default()
    }
}

async fn start(code: &str) -> Result<Sandbox, Stop> {
    Sandbox::start(Path::new(EXE), &[], with(code)).await
}

fn runs(pid: u32) -> bool {
    let out = Command::new("/bin/ps")
        .args(["-p", &pid.to_string(), "-o", "stat="])
        .output()
        .unwrap();
    let stat = String::from_utf8_lossy(&out.stdout).trim().to_string();
    !stat.is_empty() && !stat.starts_with('Z')
}

async fn ends(pid: u32) -> bool {
    for _ in 0..100 {
        if !runs(pid) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

#[tokio::test]
async fn a_call_goes_there_and_back() {
    let host = quick();
    let mut s = start("adm.log('early'); export async function search(q) { adm.log(q); return [(await adm.get('https://a.org/' + q)).text(), await adm.store.get('k'), adm.lang] }").await.unwrap();
    assert_eq!(s.exports(), ["search"]);
    for q in ["kedi", "köpek"] {
        let r = s.call("search", vec![json!(q)], &host, LONG).await.unwrap();
        assert_eq!(r, json!([format!("https://a.org/{q}"), "kept", "tr"]));
    }
    assert!(s.is_alive());
    assert_eq!(*host.logs.lock().unwrap(), ["early", "kedi", "köpek"]);
    // An error leaves it as it is; a limit ends it.
    assert!(matches!(
        s.call("yok", vec![], &host, LONG).await,
        Err(Stop::Thrown { .. })
    ));
    assert!(s.is_alive());
    assert!(matches!(
        start("export const a =").await,
        Err(Stop::Thrown { .. })
    ));
    let mut s = start("export function search() { for (;;) {} }")
        .await
        .unwrap();
    assert_eq!(s.call("search", vec![], &host, LONG).await, Err(Stop::Slow));
    assert!(!s.is_alive());
}

#[tokio::test]
async fn four_requests_at_once_and_twenty_in_all() {
    let host = quick();
    let mut s = start("export const search = async (n) => (await Promise.allSettled(Array.from({length: n}, (_, i) => adm.get('https://a.org/' + i)))).map(r => r.reason?.message ?? r.value.text())").await.unwrap();
    let r = s
        .call("search", vec![json!(21)], &host, LONG)
        .await
        .unwrap();
    assert_eq!(
        (
            host.most.load(Ordering::SeqCst),
            host.all.load(Ordering::SeqCst)
        ),
        (4, 20)
    );
    assert_eq!(r[19], "https://a.org/19");
    assert!(r[20].as_str().unwrap().contains("too many requests"), "{r}");
    // Each call counts for itself.
    assert_eq!(
        s.call("search", vec![json!(1)], &host, LONG).await.unwrap(),
        json!(["https://a.org/0"])
    );
}

#[tokio::test]
async fn large_answers_and_many_words_do_not_block_each_other() {
    let host = Made {
        size: 6_000_000,
        ..quick()
    };
    let mut s = start("export async function search() {
        const l = Array.from({length: 5}, () => adm.get('https://a.org/').then(r => { for (let i = 0; i < 30; i++) adm.log('y'.repeat(2000)); return r.text().length }));
        for (let i = 0; i < 20; i++) adm.store.set('k', 'z'.repeat(500000));
        return (await Promise.all(l)).length }").await.unwrap();
    assert_eq!(
        s.call("search", vec![], &host, LONG).await.unwrap(),
        json!(5)
    );
}

#[tokio::test]
async fn a_call_without_end_is_ended() {
    let host = Made::default();
    let mut s = start("export const search = () => adm.get('https://a.org')")
        .await
        .unwrap();
    let pid = s.pid().unwrap();
    assert!(runs(pid));
    let r = s
        .call("search", vec![], &host, Duration::from_millis(300))
        .await;
    assert_eq!(r, Err(Stop::Slow));
    assert!(!s.is_alive() && ends(pid).await);
}

#[tokio::test]
async fn a_process_that_dies_is_noticed() {
    let host = Made::default();
    let mut s = start("export const search = () => adm.get('https://a.org')")
        .await
        .unwrap();
    let pid = s.pid().unwrap();
    let begun = Instant::now();
    let (r, ()) = tokio::join!(s.call("search", vec![], &host, LONG), async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        Command::new("/bin/kill")
            .args(["-9", &pid.to_string()])
            .status()
            .unwrap();
    });
    assert_eq!(r, Err(Stop::Gone));
    assert!(!s.is_alive() && begun.elapsed() < Duration::from_secs(5));
    assert_eq!(s.call("search", vec![], &host, LONG).await, Err(Stop::Gone));
    assert!(matches!(
        Sandbox::start(Path::new("/yok"), &[], Start::default()).await,
        Err(Stop::Gone)
    ));
}

#[tokio::test]
async fn dropping_the_sandbox_ends_the_process() {
    let s = start("export const search = () => 1").await.unwrap();
    let pid = s.pid().unwrap();
    assert!(runs(pid));
    drop(s);
    assert!(ends(pid).await);
}

#[tokio::test]
async fn a_call_that_was_left_makes_the_box_useless() {
    let host = Made::default();
    let mut s = start("export const search = () => adm.get('https://a.org')")
        .await
        .unwrap();
    let left = tokio::time::timeout(
        Duration::from_millis(100),
        s.call("search", vec![], &host, LONG),
    )
    .await;
    assert!(left.is_err() && !s.is_alive());
}

#[cfg(target_os = "macos")]
#[test]
fn the_system_locks_the_box() {
    let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("x");
    let address = at.local_addr().unwrap().to_string();
    let out = |more: &[&str]| {
        let out = Command::new(EXE)
            .arg("--try-out")
            .arg(&file)
            .arg(&address)
            .args(more)
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    // Without the lock all of it works, so it is the lock that forbids it.
    assert_eq!(
        out(&["free"]),
        "locked true\nread true\nlist true\nwrite true\nconnect true\nstart true\n"
    );
    std::fs::remove_file(&file).unwrap();
    assert_eq!(
        out(&[]),
        "locked true\nread false\nlist false\nwrite false\nconnect false\nstart false\n"
    );
    assert!(!file.exists());
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn without_a_lock_nothing_runs() {
    let start = with("export const search = 1");
    let r = Sandbox::start(Path::new(EXE), &["--no-lock"], start).await;
    assert_eq!(r.err(), Some(Stop::Gone));
}
