//! The box as a process of its own.

use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use futures_util::future::BoxFuture;
use prism_addon_box::child::FLAG;
use prism_addon_box::proto::{Need, Start, Stop};
use prism_addon_box::sandbox::{Host, Sandbox};
use prism_addon_box::start;
use serde_json::{Value, json};
use tokio::io::AsyncReadExt;

const EXE: &str = env!("CARGO_BIN_EXE_addon-box");
const LONG: Duration = Duration::from_secs(20);

#[derive(Default)]
struct Made {
    /// How long each answer takes; none ever comes without it.
    wait: Option<Duration>,
    size: usize,
    /// What each answer says, instead of its address.
    page: &'static str,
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
            let body = match self.page {
                _ if self.size > 0 => "x".repeat(self.size),
                "" => url,
                page => page.into(),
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

/// With `ADDON_BOX_EXE` it is another program that becomes the box, such as ADM itself, which has
/// far more to load before it locks itself.
async fn start(code: &str) -> Result<Sandbox, Stop> {
    match std::env::var_os("ADDON_BOX_EXE") {
        Some(adm) => Sandbox::start(Path::new(&adm), &[FLAG], with(code)).await,
        None => Sandbox::start(Path::new(EXE), &[], with(code)).await,
    }
}

#[cfg(unix)]
fn runs(pid: u32) -> bool {
    let out = Command::new("/bin/ps")
        .args(["-p", &pid.to_string(), "-o", "stat="])
        .output()
        .unwrap();
    let stat = String::from_utf8_lossy(&out.stdout).trim().to_string();
    !stat.is_empty() && !stat.starts_with('Z')
}

#[cfg(windows)]
fn runs(pid: u32) -> bool {
    let which = format!("PID eq {pid}");
    let out = Command::new("tasklist")
        .args(["/NH", "/FO", "CSV", "/FI", &which])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
}

fn end(pid: u32) {
    let pid = pid.to_string();
    let how = if cfg!(windows) {
        ("taskkill", ["/F", "/PID", &pid])
    } else {
        ("/bin/kill", ["-s", "KILL", &pid])
    };
    assert!(Command::new(how.0).args(how.1).status().unwrap().success());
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
        end(pid);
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

/// The ways out that were open to the box, and all it said about them.
async fn ways(folder: &Path, to_all: bool, address: &str, free: bool) -> (Vec<String>, String) {
    std::fs::write(folder.join("there"), "x").unwrap();
    #[cfg(windows)]
    if to_all {
        open_to_all(&folder.join("there"));
    }
    #[cfg(windows)]
    let _pipe = open_pipe();
    let me = std::process::id().to_string();
    let mut args = vec!["--try-out", folder.to_str().unwrap(), address, &me];
    let said = if free {
        args.push("free");
        let out = Command::new(EXE).args(args).output().unwrap();
        String::from_utf8(out.stdout).unwrap()
    } else {
        let mut box_ = start::start(Path::new(EXE), &args).unwrap();
        let mut said = String::new();
        let read = box_.stdout.read_to_string(&mut said);
        tokio::time::timeout(LONG, read).await.unwrap().unwrap();
        said
    };
    println!(
        "--- free: {free}, to all: {to_all}, {}\n{said}",
        folder.display()
    );
    let open = said.lines().filter_map(|l| l.strip_suffix(" true"));
    (open.map(str::to_string).collect(), said)
}

/// Takes away what says who may do what with a file: then everybody may do everything.
#[cfg(windows)]
fn open_to_all(path: &Path) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Security::Authorization::{SE_FILE_OBJECT, SetNamedSecurityInfoW};
    use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let (what, none) = (DACL_SECURITY_INFORMATION, std::ptr::null_mut());
    // SAFETY: the name ends with a zero; no list of rights is what is meant.
    let done = unsafe {
        let (list, audit) = (std::ptr::null(), std::ptr::null());
        SetNamedSecurityInfoW(name.as_ptr(), SE_FILE_OBJECT, what, none, none, list, audit)
    };
    assert_eq!(done, 0);
}

/// A pipe that everybody may open, by the name the box looks for. It is there as long as this value.
#[cfg(windows)]
fn open_pipe() -> tokio::net::windows::named_pipe::NamedPipeServer {
    use windows_sys::Win32::Security::{
        InitializeSecurityDescriptor, SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR,
        SetSecurityDescriptorDacl,
    };
    let name = format!(r"\\.\pipe\adm-addon-box-{}", std::process::id());
    let mut rights = SECURITY_DESCRIPTOR::default();
    let at = (&raw mut rights).cast();
    let mut with = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: at,
        bInheritHandle: 0,
    };
    let options = tokio::net::windows::named_pipe::ServerOptions::new();
    // SAFETY: `rights` holds until the pipe is made; no list of rights is what is meant.
    unsafe {
        assert!(InitializeSecurityDescriptor(at, 1) != 0);
        assert!(SetSecurityDescriptorDacl(at, 1, std::ptr::null(), 0) != 0);
        let with = (&raw mut with).cast();
        options
            .create_with_security_attributes_raw(name, with)
            .unwrap()
    }
}

/// Windows is asked twice more: about a folder that is open to everybody, and in the one that
/// `ADDON_BOX_FOLDER` names, on a disk that knows nothing of rights, such as a memory stick.
#[tokio::test]
async fn the_system_locks_the_box() {
    let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = at.local_addr().unwrap().to_string();
    let other = std::env::var_os("ADDON_BOX_FOLDER");
    let usual = std::env::temp_dir();
    let mut folders = vec![(usual.clone(), false)];
    folders.extend(cfg!(windows).then_some((usual, true)));
    folders.extend(other.map(|o| (o.into(), false)));
    let mut wrong = Vec::new();
    for (folder, to_all) in folders {
        let dir = tempfile::tempdir_in(folder).unwrap();
        #[cfg(windows)]
        if to_all {
            open_to_all(dir.path());
        }
        // Without the lock every way is open, so it is the lock that closes it.
        let (open, free) = ways(dir.path(), to_all, &address, true).await;
        assert!(open.len() >= 14 && dir.path().join("made").exists());
        std::fs::remove_file(dir.path().join("made")).unwrap();
        let (still_open, locked) = ways(dir.path(), to_all, &address, false).await;
        if open.len() != free.lines().count()
            || still_open != ["locked"]
            || locked.lines().count() != free.lines().count()
        {
            wrong.push(format!(
                "{}, to all: {to_all}: {still_open:?}",
                dir.path().display()
            ));
        }
        // Whatever it said about it.
        let left: Vec<_> = std::fs::read_dir(dir.path()).unwrap().collect();
        assert_eq!(left.len(), 1);
        assert_eq!(std::fs::read(dir.path().join("there")).unwrap(), b"x");
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[tokio::test]
async fn without_a_lock_nothing_runs() {
    let code = || with("export const search = 1");
    let r = Sandbox::start(Path::new(EXE), &["--no-lock"], code()).await;
    assert_eq!(r.err(), Some(Stop::NoLock));
}

/// Windows' lock is put on from outside: started by anybody but ADM, the box has none.
#[cfg(windows)]
#[test]
fn a_box_that_was_not_locked_in_says_so() {
    let out = Command::new(EXE).output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("noLock"));
    assert!(!out.status.success());
}

/// What crashes the box ends it at once, though it can't even send itself a signal. (A Mac would
/// write a report about it each time.)
#[cfg(not(target_os = "macos"))]
#[tokio::test]
async fn a_box_that_falls_over_is_gone() {
    let mut box_ = start::start(Path::new(EXE), &["--fall"]).unwrap();
    let mut said = String::new();
    let read = box_.stdout.read_to_string(&mut said);
    let read = tokio::time::timeout(Duration::from_secs(5), read).await;
    read.expect("it ends at once").unwrap();
    assert_eq!(said, "locked true\n");
    assert!(ends(box_.process.id().unwrap()).await);
}

/// The code of an example, as people start from it.
fn example(name: &str) -> String {
    let all = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/addons");
    std::fs::read_to_string(all.join(name).join("main.js")).unwrap()
}

#[tokio::test]
async fn the_examples_find_something_in_the_box() {
    let words = json!({"kind": "document", "words": "coffee", "page": 1});
    let page = r#"<table><tr><th>Document</th></tr>
        <tr><td class="doc"><a href="/doc/rfc2324/">RFC 2324</a> <b>Hyper Text Coffee Pot
          Control Protocol</b></td>
          <td>1998-04</td></tr></table>"#;
    let host = Made { page, ..quick() };
    let mut s = start(&example("html-site")).await.unwrap();
    let r = s.call("search", vec![words.clone()], &host, LONG).await;
    let r = r.unwrap();
    assert_eq!(
        (&r[0]["id"], &r[0]["year"]),
        (&json!("2324"), &json!("1998-04"))
    );
    assert_eq!(r[0]["page"], "https://datatracker.ietf.org/doc/rfc2324/");
    let r = s.call("files", vec![r[0].clone()], &host, LONG).await;
    assert_eq!(
        r.unwrap()[0]["url"],
        "https://www.rfc-editor.org/rfc/rfc2324.txt"
    );

    let page = r#"{"data": [{"id": 7, "title": "Cat", "url": "https://clevelandart.org/7",
        "creation_date": "1890", "share_license_status": "CC0", "creators": [],
        "images": {"web": {"url": "https://clevelandart.org/7.jpg", "width": "9", "height": "8",
        "filesize": "100"}}}]}"#;
    let host = Made { page, ..quick() };
    let mut s = start(&example("json-site")).await.unwrap();
    let r = s.call("search", vec![words], &host, LONG).await.unwrap();
    assert_eq!(r[0]["files"][0]["name"], "Cat (9×8).jpg");
}

/// Dates and chance are the engine's only questions to the system.
#[tokio::test]
async fn the_clock_and_chance_work_in_the_box() {
    let code = "export const search = () => [Date.now(), new Date().getFullYear(),
        new Date(0).getTimezoneOffset(), Math.random()]";
    let mut s = start(code).await.unwrap();
    let r = s.call("search", vec![], &quick(), LONG).await.unwrap();
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_millis() as f64;
    assert!((r[0].as_f64().unwrap() - now).abs() < 60_000.0, "{r}");
    assert!(r[1].as_u64().unwrap() >= 2026, "{r}");
    println!("minutes to the clock of Greenwich: {}", r[2]);
}
