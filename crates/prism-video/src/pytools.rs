//! Optional Python tools (gallery-dl, the speech recognizer), each in its own environment
//! inside the tools folder. Nothing on the computer is used or changed: `uv` is downloaded
//! once (SHA-256 verified like the other tools) and brings its own Python.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::error::{Result, VideoError};
use crate::model::VideoOptions;
use crate::process;
use crate::tools::{self, Http, ProgressFn, Tool, ToolPhase, ToolProgress};

/// The Python the environments are made with.
const PYTHON: &str = "3.13";
/// Downloads Python and the packages: slow lines need their time.
const INSTALL_TIME: Duration = Duration::from_secs(30 * 60);

/// One environment: `tools/<dir>/`.
pub(crate) struct PyEnv {
    pub tool: Tool,
    pub dir: &'static str,
    pub packages: &'static [&'static str],
}

impl PyEnv {
    fn root(&self, tools_dir: &Path) -> PathBuf {
        tools_dir.join(self.dir)
    }

    fn bin(&self, tools_dir: &Path, name: &str) -> PathBuf {
        let bin = if cfg!(windows) { "Scripts" } else { "bin" };
        self.root(tools_dir)
            .join(bin)
            .join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
    }

    pub fn python(&self, tools_dir: &Path) -> PathBuf {
        self.bin(tools_dir, "python")
    }

    /// Written last: an install that broke off is not taken for a finished one.
    fn marker(&self, tools_dir: &Path) -> PathBuf {
        self.root(tools_dir).join("adm-ready.txt")
    }

    /// Installed, with the packages this version of the app asks for.
    pub fn ready(&self, tools_dir: &Path) -> bool {
        std::fs::read_to_string(self.marker(tools_dir)).is_ok_and(|t| t == self.packages.join("\n"))
            && self.python(tools_dir).exists()
    }

    /// When it was last installed or updated.
    pub fn age(&self, tools_dir: &Path) -> Option<Duration> {
        std::fs::metadata(self.marker(tools_dir))
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
    }

    /// Installs the environment, or brings its packages up to date.
    pub async fn install(
        &self,
        tools_dir: &Path,
        opts: &VideoOptions,
        progress: ProgressFn<'_>,
    ) -> Result<()> {
        let uv = ensure_uv(tools_dir, opts, progress).await?;
        let at = |phase| {
            progress(ToolProgress {
                tool: self.tool,
                phase,
                downloaded: 0,
                total: None,
            })
        };
        at(ToolPhase::Downloading);
        let root = self.root(tools_dir);
        let root = root.to_string_lossy();
        if !self.python(tools_dir).exists() {
            run_uv(
                &uv,
                tools_dir,
                opts,
                self.tool,
                &["venv", "--clear", "--python", PYTHON, &root],
            )
            .await?;
        }
        let python = self.python(tools_dir);
        let python = python.to_string_lossy();
        // Ready-made packages only: building one would run its code and need a compiler.
        let mut args = vec![
            "pip",
            "install",
            "--upgrade",
            "--only-binary",
            ":all:",
            "--python",
            &python,
        ];
        args.extend(self.packages);
        run_uv(&uv, tools_dir, opts, self.tool, &args).await?;
        std::fs::write(self.marker(tools_dir), self.packages.join("\n"))?;
        // The packages are linked or copied into the environment; the cache only takes space.
        let _ = std::fs::remove_dir_all(tools_dir.join("uv-cache"));
        at(ToolPhase::Installed);
        Ok(())
    }
}

/// uv's release file for this computer.
pub(crate) fn uv_asset() -> Option<&'static str> {
    use std::env::consts::{ARCH, OS};
    Some(match (OS, ARCH) {
        ("macos", "aarch64") => "uv-aarch64-apple-darwin.tar.gz",
        ("macos", "x86_64") => "uv-x86_64-apple-darwin.tar.gz",
        ("linux", "x86_64") => "uv-x86_64-unknown-linux-gnu.tar.gz",
        ("linux", "aarch64") => "uv-aarch64-unknown-linux-gnu.tar.gz",
        ("windows", "x86_64") => "uv-x86_64-pc-windows-msvc.zip",
        ("windows", "aarch64") => "uv-aarch64-pc-windows-msvc.zip",
        _ => return None,
    })
}

async fn ensure_uv(
    tools_dir: &Path,
    opts: &VideoOptions,
    progress: ProgressFn<'_>,
) -> Result<PathBuf> {
    let exe = tools_dir.join(Tool::Uv.exe_name());
    if exe.is_file() {
        return Ok(exe);
    }
    let asset = uv_asset()
        .ok_or_else(|| VideoError::Unsupported("no uv build for this computer".into()))?;
    let repo = "astral-sh/uv";
    let http = Http::new(opts)?;
    let tag = http.latest_tag(repo).await?;
    let sums = http
        .text(&tools::release_url(repo, &tag, &format!("{asset}.sha256")))
        .await?;
    let sha = tools::parse_single_checksum(&sums)
        .ok_or_else(|| VideoError::ChecksumMissing(asset.into()))?;
    tokio::fs::create_dir_all(tools_dir).await?;
    let archive = tools::temp_path(tools_dir, "uv-archive");
    http.download_verified(
        Tool::Uv,
        &tools::release_url(repo, &tag, asset),
        &archive,
        &sha,
        progress,
    )
    .await?;
    let (from, dir, zipped) = (
        archive.clone(),
        tools_dir.to_path_buf(),
        asset.ends_with(".zip"),
    );
    let res = tokio::task::spawn_blocking(move || {
        let wanted = [Tool::Uv.exe_name()];
        let found = if zipped {
            tools::extract_zip(&from, &wanted, &dir)?
        } else {
            tools::extract_tar_gz(&from, &wanted, &dir)?
        };
        tools::install_extracted(found, &wanted, &dir)
    })
    .await
    .map_err(|e| VideoError::Other(e.to_string()));
    let _ = tokio::fs::remove_file(&archive).await;
    res??;
    Ok(exe)
}

/// Runs uv with everything it keeps inside the tools folder.
async fn run_uv(
    uv: &Path,
    tools_dir: &Path,
    opts: &VideoOptions,
    tool: Tool,
    args: &[&str],
) -> Result<()> {
    let mut cmd = process::command(uv);
    cmd.args(args)
        .env("UV_CACHE_DIR", tools_dir.join("uv-cache"))
        .env("UV_PYTHON_INSTALL_DIR", tools_dir.join("python"))
        .env("UV_PYTHON_PREFERENCE", "only-managed")
        .env("UV_PYTHON_INSTALL_BIN", "0")
        .env("UV_NO_CONFIG", "1")
        .env("UV_NO_PROGRESS", "1")
        .env_remove("VIRTUAL_ENV")
        .env_remove("PYTHONPATH")
        .env_remove("PYTHONHOME");
    if let Some(p) = &opts.proxy {
        cmd.env("ALL_PROXY", p);
    }
    let out = process::capture(tool, &mut cmd, INSTALL_TIME).await?;
    if out.status.success() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&out.stderr);
    Err(VideoError::ToolFailed {
        tool,
        code: out.status.code(),
        message: text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(400)
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENV: PyEnv = PyEnv {
        tool: Tool::GalleryDl,
        dir: "test-env",
        packages: &["one", "two"],
    };

    #[test]
    fn an_unfinished_install_is_not_ready() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!ENV.ready(dir.path()));
        let python = ENV.python(dir.path());
        std::fs::create_dir_all(python.parent().unwrap()).unwrap();
        std::fs::write(&python, "").unwrap();
        assert!(!ENV.ready(dir.path()), "no marker yet");
        std::fs::write(ENV.marker(dir.path()), "one\ntwo").unwrap();
        assert!(ENV.ready(dir.path()));
        // A later version of the app that needs other packages installs them.
        std::fs::write(ENV.marker(dir.path()), "one").unwrap();
        assert!(!ENV.ready(dir.path()));
    }
}
