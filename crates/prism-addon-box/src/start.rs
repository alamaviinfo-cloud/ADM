//! Starts the process that becomes the box.

use std::io;
use std::path::Path;

use tokio::io::{AsyncRead, AsyncWrite};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::Process;

/// A process and the two ends of the line to it. It gets nothing of ADM's environment.
pub struct Started {
    pub process: Process,
    pub stdin: Box<dyn AsyncWrite + Send + Unpin>,
    pub stdout: Box<dyn AsyncRead + Send + Unpin>,
}

/// Starts `exe` so that it can lock itself.
#[cfg(windows)]
pub fn start(exe: &Path, args: &[&str]) -> io::Result<Started> {
    windows::start(exe, args)
}

#[cfg(not(windows))]
pub fn start(exe: &Path, args: &[&str]) -> io::Result<Started> {
    use std::process::Stdio;
    let mut child = tokio::process::Command::new(exe)
        .args(args)
        .env_clear()
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let gone = || io::Error::from(io::ErrorKind::BrokenPipe);
    Ok(Started {
        stdin: Box::new(child.stdin.take().ok_or_else(gone)?),
        stdout: Box::new(child.stdout.take().ok_or_else(gone)?),
        process: Process(child),
    })
}

/// Ends with this value.
#[cfg(not(windows))]
pub struct Process(tokio::process::Child);

#[cfg(not(windows))]
impl Process {
    pub fn id(&self) -> Option<u32> {
        self.0.id()
    }

    pub fn kill(&mut self) {
        let _ = self.0.start_kill();
    }

    pub fn runs(&mut self) -> bool {
        matches!(self.0.try_wait(), Ok(None))
    }
}
