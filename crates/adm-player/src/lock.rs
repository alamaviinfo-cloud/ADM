//! Shuts this process in: a film is somebody else's data, and VLC reads a hundred formats. What
//! gets in through a broken film can write nothing, start nothing, reach no other computer, and
//! read none of the person's files but subtitles.

use std::ffi::{CStr, CString, c_char, c_int};
use std::path::Path;

use anyhow::{Result, bail};

unsafe extern "C" {
    fn sandbox_init(profile: *const c_char, flags: u64, error: *mut *mut c_char) -> c_int;
    fn sandbox_free_error(error: *mut c_char);
}

fn quoted(p: &Path) -> String {
    let real = p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    format!("{:?}", real.to_string_lossy())
}

/// The last rule that fits is the one that counts.
fn rules(engine: &Path, own: &Path, home: &Path) -> String {
    let library = |name: &str| quoted(&home.join("Library").join(name));
    format!(
        r#"(version 1)
(allow default)
(deny process-exec*)
(deny process-fork)
(deny lsopen)
(deny appleevent-send)
(deny network*)
(allow network* (remote ip "localhost:*"))
(deny file-write*)
(allow file-write* (subpath "/private/var/folders") (subpath "/dev"))
(deny file-read-data (subpath "/Users") (subpath "/Volumes"))
(allow file-read-data (subpath {engine}) (subpath {own}) (subpath {fonts}))
(allow file-read-data (regex #"\.([sS][rR][tT]|[vV][tT][tT]|[aA][sS][sS]|[sS][sS][aA]|[sS][uU][bB]|[iI][dD][xX])$"))
"#,
        engine = quoted(engine),
        own = quoted(own),
        fonts = library("Fonts"),
    )
}

/// For good: nothing in here can open it again.
pub fn shut(engine: &Path, own: &Path) -> Result<()> {
    let home = std::env::home_dir().unwrap_or_else(|| "/var/empty".into());
    let rules = CString::new(rules(engine, own, &home))?;
    let mut error = std::ptr::null_mut();
    // SAFETY: a valid string, and a place for an error that is given back below.
    unsafe {
        if sandbox_init(rules.as_ptr(), 0, &mut error) != 0 {
            let said = if error.is_null() {
                String::new()
            } else {
                let said = CStr::from_ptr(error).to_string_lossy().into_owned();
                sandbox_free_error(error);
                said
            };
            bail!("the lock didn't close: {said}");
        }
    }
    Ok(())
}

/// Asks the system to open something, which would happen outside of the lock.
fn opens(path: &str) -> bool {
    use objc2_foundation::{NSString, NSURL};
    let url = NSURL::fileURLWithPath(&NSString::from_str(path));
    objc2_app_kit::NSWorkspace::sharedWorkspace().openURL(&url)
}

/// Tries what a broken film might, for the tests: every line has to say "no" but the last ones.
pub fn try_it() -> Vec<(&'static str, bool)> {
    use std::net::{TcpListener, TcpStream};
    let home = std::env::home_dir().unwrap_or_default();
    let out = "1.1.1.1:443".parse().unwrap();
    let wait = std::time::Duration::from_secs(3);
    let free = TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr());
    let listens = std::env::var("ADM_TRY_PORT").ok();
    let settings = home.join("Library/Preferences/.GlobalPreferences.plist");
    let here = listens.map(|p| TcpStream::connect(format!("127.0.0.1:{p}")).is_ok());
    vec![
        ("write", std::fs::write(home.join("adm-try"), "x").is_ok()),
        ("list", std::fs::read_dir(home.join("Documents")).is_ok()),
        ("listen", free.is_ok()),
        (
            "start",
            std::process::Command::new("/usr/bin/true").status().is_ok(),
        ),
        ("open", opens("/System/Applications/Calculator.app")),
        ("settings", std::fs::read(&settings).is_ok()),
        ("out", TcpStream::connect_timeout(&out, wait).is_ok()),
        ("here", here.unwrap_or(true)),
    ]
}
