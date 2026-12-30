//! VLC's engine: fetched from VideoLAN itself when somebody installs the player, checked against
//! VideoLAN's sum and its signature, and kept in ADM's own folder. ADM ships nothing of VLC.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use futures_util::StreamExt;
use reqwest::StatusCode;
use reqwest::header::RANGE;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};
use tokio::time::Instant;

use crate::events::CoreEvent;
use crate::manager::Core;

/// Being installed already.
pub const BUSY: &str = "player-busy";
/// A film is open.
pub const OPEN: &str = "player-open";
/// VideoLAN can't be reached.
pub const SILENT: &str = "player-silent";
/// What came isn't what VideoLAN published.
pub const NOT_GENUINE: &str = "player-not-genuine";
/// The engine is there but doesn't start on this computer.
pub const WONT_START: &str = "player-wont-start";
pub const UNSUPPORTED: &str = "player-unsupported";

/// Where VideoLAN publishes VLC; `last/` holds the newest, `3.0.x/` each version.
const VIDEOLAN: &str = "https://download.videolan.org/pub/videolan/vlc";
/// VideoLAN's own server can be very slow for the big file (28 KB/s where a mirror gave 2.9 MB/s);
/// this one sends each request on to a mirror. The sum always comes from the server itself.
const MIRRORS: &str = "https://get.videolan.org/vlc";
/// Taken when `last/` has no 3.0 any more.
const KNOWN: &str = "3.0.24";
/// Signed by VideoLAN's own Apple developer account.
const SIGNED: &str = r#"anchor apple generic and certificate leaf[subject.OU] = "75GAHG3SZQ""#;
const PREFIX: &str = "vlc-";
const MAX_DMG: u64 = 400 * 1024 * 1024;
/// Bytes a second below which another mirror is tried.
const SLOW: f64 = 200.0 * 1024.0;

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerInfo {
    /// Whether there is a player for this computer.
    pub supported: bool,
    pub installed: Option<String>,
    /// Newest version, when VideoLAN could be asked.
    pub newest: Option<String>,
    /// What has to be downloaded for it.
    pub bytes: u64,
    /// What it takes on the disk.
    pub on_disk: u64,
    pub installing: bool,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum InstallStep {
    Downloading,
    Checking,
    Copying,
    Done,
}

/// One version for this processor.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Offer {
    version: String,
    url: String,
    bytes: u64,
}

/// What there is of the file so far.
struct Got {
    file: tokio::fs::File,
    sum: Sha256,
    done: u64,
}

/// Where it comes from and whose it has to be; tests have their own.
struct Source {
    base: String,
    /// Sends each request on to one of VideoLAN's mirrors, another one each time.
    mirrors: String,
    /// How long a mirror may be slow.
    patience: Duration,
    signed: String,
}

impl Default for Source {
    fn default() -> Self {
        Self {
            base: VIDEOLAN.into(),
            mirrors: MIRRORS.into(),
            patience: Duration::from_secs(8),
            signed: SIGNED.into(),
        }
    }
}

fn processor() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "intel64"
    }
}

/// `3.0.24` as numbers; nothing for 4.0, betas and the like.
fn three_line(version: &str) -> Option<Vec<u32>> {
    let numbers: Option<Vec<u32>> = version.split('.').map(|n| n.parse().ok()).collect();
    numbers.filter(|n| n.starts_with(&[3, 0]) && n.len() > 2)
}

/// The newest 3.0.x for `processor` on VideoLAN's page of files.
fn newest_in(page: &str, folder: &str, processor: &str) -> Option<Offer> {
    let end = format!("-{processor}.dmg");
    let line = |line: &str| {
        let file = line.split_once("href=\"")?.1.split_once('"')?.0;
        let version = file.strip_prefix(PREFIX)?.strip_suffix(&end)?;
        let numbers = three_line(version)?;
        let bytes = line.split_whitespace().last()?.parse().unwrap_or(0);
        let offer = Offer {
            version: version.into(),
            url: format!("{folder}/{file}"),
            bytes,
        };
        Some((numbers, offer))
    };
    let newest = page.lines().filter_map(line).max_by_key(|(n, _)| n.clone());
    newest.map(|(_, offer)| offer)
}

impl Core {
    fn player_home(&self) -> PathBuf {
        self.0.data_dir.join("player")
    }

    /// The folder with VLC's `lib` and `plugins`, when it is installed.
    pub fn player_dir(&self) -> Option<PathBuf> {
        installed(&self.player_home()).map(|(dir, _)| dir)
    }

    /// What is installed and what VideoLAN has; asks VideoLAN only with `look`.
    pub async fn player_info(&self, look: bool) -> PlayerInfo {
        let home = self.player_home();
        let mut info = PlayerInfo {
            supported: cfg!(target_os = "macos"),
            installing: self.0.play.installing.try_lock().is_err(),
            ..Default::default()
        };
        let there = tokio::task::spawn_blocking(move || {
            installed(&home).map(|(dir, version)| (version, weight(&dir)))
        });
        if let Ok(Some((version, weight))) = there.await {
            (info.installed, info.on_disk) = (Some(version), weight);
        }
        if look && info.supported {
            match self.player_offer(&Source::default()).await {
                Ok(o) => (info.newest, info.bytes) = (Some(o.version), o.bytes),
                Err(e) => tracing::info!("VideoLAN wasn't reached: {e:#}"),
            }
        }
        info
    }

    fn player_client(&self) -> Result<reqwest::Client> {
        let mut b = reqwest::Client::builder()
            .user_agent("ADM")
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(30));
        if let Some(proxy) = self.proxy_url_for(VIDEOLAN) {
            b = b.proxy(reqwest::Proxy::all(&proxy)?);
        }
        Ok(b.build()?)
    }

    async fn player_ask(&self, url: &str) -> Result<reqwest::Response> {
        self.player_ask_from(url, 0).await
    }

    /// `url` without its first `from` bytes, where the server can do that.
    async fn player_ask_from(&self, url: &str, from: u64) -> Result<reqwest::Response> {
        let mut ask = self.player_client()?.get(url);
        if from > 0 {
            ask = ask.header(RANGE, format!("bytes={from}-"));
        }
        let answer = ask.send().await;
        let answer = answer.and_then(reqwest::Response::error_for_status);
        answer.map_err(|e| anyhow!(e).context(SILENT))
    }

    async fn player_offer(&self, source: &Source) -> Result<Offer> {
        for folder in ["last", KNOWN] {
            let folder = format!("{}/{folder}/macosx", source.base);
            let page = self.player_ask(&format!("{folder}/")).await?;
            let page = page.text().await.map_err(|e| anyhow!(e).context(SILENT))?;
            if let Some(offer) = newest_in(&page, &folder, processor()) {
                return Ok(offer);
            }
        }
        bail!(SILENT)
    }

    /// Fetches and installs the newest engine. `player` is ADM's film window: it starts the
    /// engine once, so that what doesn't work isn't installed and the first film needn't wait.
    pub async fn player_install(&self, player: Option<PathBuf>) -> Result<String> {
        self.player_install_from(&Source::default(), player).await
    }

    async fn player_install_from(
        &self,
        source: &Source,
        player: Option<PathBuf>,
    ) -> Result<String> {
        if !cfg!(target_os = "macos") {
            bail!(UNSUPPORTED);
        }
        let _one = self
            .0
            .play
            .installing
            .try_lock()
            .map_err(|_| anyhow!(BUSY))?;
        let home = self.player_home();
        let offer = self.player_offer(source).await?;
        if installed(&home).is_some_and(|(_, v)| v == offer.version) {
            return Ok(offer.version);
        }
        let work = home.join("new");
        let (h, w) = (home.clone(), work.clone());
        tokio::task::spawn_blocking(move || {
            tidy(&h);
            std::fs::create_dir_all(w)
        })
        .await??;
        let done = self.player_bring(source, &offer, &home, player).await;
        // Whatever happened, only the engine itself stays.
        let _ = tokio::task::spawn_blocking(move || tidy(&home)).await;
        done?;
        if !self.play_any_open() {
            let home = self.player_home();
            let _ = tokio::task::spawn_blocking(move || forget_older(&home)).await;
        }
        self.player_step(InstallStep::Done, offer.bytes, offer.bytes);
        Ok(offer.version)
    }

    fn player_step(&self, step: InstallStep, done: u64, total: u64) {
        self.emit(CoreEvent::PlayerInstall { step, done, total });
    }

    async fn player_bring(
        &self,
        source: &Source,
        offer: &Offer,
        home: &Path,
        player: Option<PathBuf>,
    ) -> Result<()> {
        let sum = self.player_ask(&format!("{}.sha256", offer.url)).await?;
        let sum = sum.text().await.map_err(|e| anyhow!(e).context(SILENT))?;
        let sum = sum.split_whitespace().next().unwrap_or_default();
        if sum.len() != 64 {
            bail!(NOT_GENUINE);
        }
        let dmg = home.join("new/vlc.dmg");
        let got = self.player_fetch(source, offer, &dmg).await?;
        self.player_step(InstallStep::Checking, offer.bytes, offer.bytes);
        if !got.eq_ignore_ascii_case(sum) {
            bail!(NOT_GENUINE);
        }
        let core = self.clone();
        let (home, offer, signed) = (home.to_path_buf(), offer.clone(), source.signed.clone());
        tokio::task::spawn_blocking(move || {
            let copying = || core.player_step(InstallStep::Copying, offer.bytes, offer.bytes);
            unpack(&dmg, &home, &signed, copying)?;
            let new = home.join("new/engine");
            if let Some(player) = player {
                start_once(&player, &new)?;
            }
            // The very last step: until here the old one is what is installed.
            let to = home.join(format!("{PREFIX}{}", offer.version));
            // Half of one, from a removal that was cut short.
            match std::fs::remove_dir_all(&to) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
            Ok(std::fs::rename(new, to)?)
        })
        .await?
    }

    /// Fetches the engine into `to` and gives its sum: from a mirror, from another one when that
    /// is slow or fails, and at last from VideoLAN's own server.
    async fn player_fetch(&self, source: &Source, offer: &Offer, to: &Path) -> Result<String> {
        let name = offer.url.rsplit('/').next().unwrap_or_default();
        let mirror = format!("{}/{}/macosx/{name}", source.mirrors, offer.version);
        let mut got = Got {
            file: tokio::fs::File::create(to).await?,
            sum: Sha256::new(),
            done: 0,
        };
        let mut wrong = anyhow!(SILENT);
        // The third one may be slow: then it is probably the line here.
        let patience = Some(source.patience);
        for (url, patience) in [
            (&mirror, patience),
            (&mirror, patience),
            (&mirror, None),
            (&offer.url, None),
        ] {
            match self.player_fetch_on(url, patience, offer, &mut got).await {
                Ok(true) => {
                    got.file.flush().await?;
                    got.file.sync_all().await?;
                    return Ok(hex::encode(got.sum.finalize()));
                }
                Ok(false) => tracing::info!("a slow mirror is left at {} bytes", got.done),
                Err(e) if e.to_string() == SILENT => {
                    tracing::info!("no engine from {url}: {e:#}");
                    wrong = e;
                }
                Err(e) => return Err(e),
            }
        }
        Err(wrong)
    }

    /// Goes on with `got` from `url`; `false` when it was too slow for `patience`.
    async fn player_fetch_on(
        &self,
        url: &str,
        patience: Option<Duration>,
        offer: &Offer,
        got: &mut Got,
    ) -> Result<bool> {
        let answer = self.player_ask_from(url, got.done).await?;
        if got.done > 0 && answer.status() != StatusCode::PARTIAL_CONTENT {
            got.file.set_len(0).await?;
            got.file.rewind().await?;
            (got.sum, got.done) = (Sha256::new(), 0);
        }
        let total = answer
            .content_length()
            .map_or(offer.bytes, |rest| got.done + rest);
        let (mut said, mut looked_at) = (got.done, got.done);
        let mut look = patience.map(|p| tokio::time::interval_at(Instant::now() + p, p));
        let mut data = answer.bytes_stream();
        loop {
            let looked = async {
                match &mut look {
                    Some(look) => look.tick().await,
                    None => std::future::pending().await,
                }
            };
            let piece = tokio::select! {
                piece = data.next() => piece,
                _ = looked => {
                    let enough = SLOW * patience.unwrap_or_default().as_secs_f64();
                    if ((got.done - looked_at) as f64) < enough {
                        return Ok(false);
                    }
                    looked_at = got.done;
                    continue;
                }
            };
            let Some(piece) = piece else { return Ok(true) };
            let piece = piece.map_err(|e| anyhow!(e).context(SILENT))?;
            got.sum.update(&piece);
            got.file.write_all(&piece).await?;
            got.done += piece.len() as u64;
            if got.done > MAX_DMG {
                bail!(NOT_GENUINE);
            }
            if got.done - said >= 512 * 1024 || got.done == total {
                said = got.done;
                self.player_step(InstallStep::Downloading, got.done, total);
            }
        }
    }

    /// Removes the engine; places in films are kept.
    pub async fn player_remove(&self) -> Result<()> {
        let _one = self
            .0
            .play
            .installing
            .try_lock()
            .map_err(|_| anyhow!(BUSY))?;
        if self.play_any_open() {
            bail!(OPEN);
        }
        let home = self.player_home();
        tokio::task::spawn_blocking(move || {
            tidy(&home);
            match std::fs::remove_dir_all(&home) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            }
        })
        .await??;
        Ok(())
    }

    /// Clears what an installation left that was cut short, and engines no longer used.
    pub(crate) fn player_tidy(&self) {
        let home = self.player_home();
        if home.exists() {
            std::thread::spawn(move || {
                tidy(&home);
                forget_older(&home);
            });
        }
    }
}

/// All installed versions, oldest first.
fn versions(home: &Path) -> Vec<(Vec<u32>, PathBuf, String)> {
    let all = std::fs::read_dir(home).into_iter().flatten().flatten();
    let mut all: Vec<_> = all
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let version = name.strip_prefix(PREFIX)?;
            let numbers = three_line(version)?;
            let whole = e.path().join("lib").is_dir() && e.path().join("plugins").is_dir();
            whole.then(|| (numbers, e.path(), version.to_string()))
        })
        .collect();
    all.sort();
    all
}

fn installed(home: &Path) -> Option<(PathBuf, String)> {
    versions(home).pop().map(|(_, dir, version)| (dir, version))
}

fn forget_older(home: &Path) {
    let mut all = versions(home);
    all.pop();
    for (_, dir, _) in all {
        let _ = std::fs::remove_dir_all(dir);
    }
}

fn weight(dir: &Path) -> u64 {
    let all = std::fs::read_dir(dir).into_iter().flatten().flatten();
    all.map(|e| match e.metadata() {
        Ok(m) if m.is_dir() => weight(&e.path()),
        Ok(m) => m.len(),
        Err(_) => 0,
    })
    .sum()
}

/// Detaches and deletes what an installation works with.
fn tidy(home: &Path) {
    let work = home.join("new");
    if !work.exists() {
        return;
    }
    let mount = work.join("mount");
    if is_mounted(&mount) {
        detach(&mount);
    }
    // Never into an image that is still mounted; it is read-only anyway.
    if !is_mounted(&mount)
        && let Err(e) = std::fs::remove_dir_all(&work)
    {
        tracing::warn!("{} stays: {e}", work.display());
    }
}

#[cfg(unix)]
fn is_mounted(dir: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let device = |p: &Path| std::fs::metadata(p).ok().map(|m| m.dev());
    dir.parent()
        .is_some_and(|up| device(dir).is_some_and(|d| Some(d) != device(up)))
}

#[cfg(not(unix))]
fn is_mounted(_: &Path) -> bool {
    false
}

fn detach(mount: &Path) {
    let plain = [OsStr::new("detach"), mount.as_os_str()];
    if run("/usr/bin/hdiutil", plain).is_err() {
        let force = [
            OsStr::new("detach"),
            OsStr::new("-force"),
            mount.as_os_str(),
        ];
        if let Err(e) = run("/usr/bin/hdiutil", force) {
            tracing::warn!("VLC's image stays mounted: {e:#}");
        }
    }
}

fn run<S: AsRef<OsStr>>(program: &str, args: impl IntoIterator<Item = S>) -> Result<()> {
    let out = Command::new(program).args(args).output();
    let out = out.with_context(|| program.to_string())?;
    if !out.status.success() {
        bail!("{program}: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

/// Takes `lib` and `plugins` out of VideoLAN's image into `new/engine`, when it is really theirs.
fn unpack(dmg: &Path, home: &Path, signed: &str, copying: impl Fn()) -> Result<()> {
    let mount = home.join("new/mount");
    std::fs::create_dir_all(&mount)?;
    let args = [
        OsStr::new("attach"),
        OsStr::new("-nobrowse"),
        OsStr::new("-readonly"),
        OsStr::new("-noautoopen"),
        OsStr::new("-mountpoint"),
        mount.as_os_str(),
        dmg.as_os_str(),
    ];
    run("/usr/bin/hdiutil", args)?;
    let taken = (|| {
        let app = mount.join("VLC.app");
        // A link would lead out of what is being checked.
        let real = std::fs::symlink_metadata(&app).is_ok_and(|m| m.is_dir());
        let requirement = format!("-R={signed}");
        let args = ["--verify", "--deep", "--strict", &requirement].map(OsStr::new);
        let checked = run(
            "/usr/bin/codesign",
            args.into_iter().chain([app.as_os_str()]),
        );
        if let Err(e) = checked.and_then(|()| real.then_some(()).context("no VLC.app")) {
            return Err(e.context(NOT_GENUINE));
        }
        copying();
        for part in ["lib", "plugins"] {
            // Keeps the dates: VLC's list of its plugins is only good with them, and without it
            // the first start takes half a minute.
            let from = app.join("Contents/MacOS").join(part);
            let to = home.join("new/engine").join(part);
            run("/usr/bin/ditto", [from, to])?;
        }
        Ok(())
    })();
    detach(&mount);
    taken
}

/// Starts the engine without a film: `adm-player --check --engine <dir>`.
fn start_once(player: &Path, engine: &Path) -> Result<()> {
    let mut child = Command::new(player)
        .arg("--check")
        .arg("--engine")
        .arg(engine)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .context(WONT_START)?;
    let begun = std::time::Instant::now();
    loop {
        match child.try_wait()? {
            Some(s) if s.success() => return Ok(()),
            Some(s) => return Err(anyhow!("it ended with {s}").context(WONT_START)),
            None if begun.elapsed() > Duration::from_secs(300) => {
                let _ = child.kill();
                let _ = child.wait();
                bail!(WONT_START);
            }
            None => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<a href="../">../</a>
<a href="vlc-3.0.9-arm64.dmg">vlc-3.0.9-arm64.dmg</a>    21-Sep-2026 17:07    1
<a href="vlc-3.0.24-arm64.dmg">vlc-3.0.24-arm64.dmg</a>  21-Sep-2026 17:07    56960605
<a href="vlc-3.0.24-arm64.dmg.sha256">vlc-3.0.24-arm64.dmg.sha256</a>  21-Sep-2026 17:07  87
<a href="vlc-3.0.24-intel64.dmg">vlc-3.0.24-intel64.dmg</a>  21-Sep-2026 17:07  63465193
<a href="vlc-3.0.30-beta1-arm64.dmg">x</a>  21-Sep-2026 17:07  5
<a href="vlc-4.0.0-arm64.dmg">vlc-4.0.0-arm64.dmg</a>  21-Sep-2026 17:07  5
<a href="vlc-3.1.0-arm64.dmg">vlc-3.1.0-arm64.dmg</a>  21-Sep-2026 17:07  5"#;

    #[test]
    fn only_the_three_line() {
        let of = |processor| newest_in(PAGE, "https://x/last/macosx", processor).unwrap();
        assert_eq!(
            of("arm64"),
            Offer {
                version: "3.0.24".into(),
                url: "https://x/last/macosx/vlc-3.0.24-arm64.dmg".into(),
                bytes: 56_960_605,
            }
        );
        assert_eq!(of("intel64").bytes, 63_465_193);
        assert_eq!(newest_in(PAGE, "x", "riscv"), None);
        assert_eq!(
            newest_in("<a href=\"vlc-4.0.0-arm64.dmg\"> 5", "x", "arm64"),
            None
        );
    }

    #[cfg(target_os = "macos")]
    mod mac {
        use super::super::*;
        use crate::manager::CoreOptions;
        use axum::Router;
        use axum::body::{Body, Bytes};
        use axum::extract::Path as Asked;
        use axum::http::{HeaderMap, StatusCode};
        use axum::response::IntoResponse;
        use std::collections::HashMap;
        use std::sync::{Arc, Mutex};

        /// Any VLC.app that is signed at all.
        const ANY: &str = r#"identifier "org.videolan.vlc""#;

        async fn core(dir: &Path) -> Core {
            Core::start(CoreOptions {
                data_dir: dir.join("data"),
                ipc: false,
                clipboard: false,
            })
            .await
            .unwrap()
        }

        /// An image with a VLC.app that is signed, but by nobody.
        fn image(dir: &Path) -> Vec<u8> {
            let app = dir.join("image/VLC.app/Contents");
            for d in ["MacOS/lib", "MacOS/plugins"] {
                std::fs::create_dir_all(app.join(d)).unwrap();
                std::fs::write(app.join(d).join("a.txt"), "engine").unwrap();
            }
            std::fs::copy("/usr/bin/true", app.join("MacOS/VLC")).unwrap();
            std::fs::write(
                app.join("Info.plist"),
                r#"<?xml version="1.0"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>org.videolan.vlc</string><key>CFBundleExecutable</key><string>VLC</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>"#,
            )
            .unwrap();
            let bundle = dir.join("image/VLC.app");
            let sign = ["--force", "--deep", "--sign", "-"].map(OsStr::new);
            run(
                "/usr/bin/codesign",
                sign.into_iter().chain([bundle.as_os_str()]),
            )
            .unwrap();
            let dmg = dir.join("i.dmg");
            let make = ["create", "-quiet", "-ov", "-fs", "HFS+", "-srcfolder"].map(OsStr::new);
            let folder = dir.join("image");
            run(
                "/usr/bin/hdiutil",
                make.into_iter()
                    .chain([folder.as_os_str(), dmg.as_os_str()]),
            )
            .unwrap();
            std::fs::read(dmg).unwrap()
        }

        /// VideoLAN's server with one version; `sum` instead of the right one.
        async fn videolan(version: &str, dmg: &[u8], sum: Option<&str>) -> String {
            let file = format!("vlc-{version}-{}.dmg", processor());
            let right = hex::encode(Sha256::digest(dmg));
            let page = format!(
                "<a href=\"{file}\">{file}</a>  1-Jan-2026 1:00  {}",
                dmg.len()
            );
            let sum = format!("{}  {file}", sum.unwrap_or(&right));
            let files: HashMap<String, Vec<u8>> = HashMap::from([
                ("last/macosx/".into(), page.into_bytes()),
                (format!("last/macosx/{file}"), dmg.to_vec()),
                (format!("last/macosx/{file}.sha256"), sum.into_bytes()),
            ]);
            let files = Arc::new(files);
            let answer = move |Asked(path): Asked<String>| {
                let found = files.get(&path).cloned();
                async move { found.ok_or(StatusCode::NOT_FOUND) }
            };
            let app = Router::new().route("/{*path}", axum::routing::get(answer));
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            tokio::spawn(async move { axum::serve(listener, app).await });
            base
        }

        fn source(base: String, signed: &str) -> Source {
            Source {
                // No mirrors there, unless a test has some.
                mirrors: format!("{base}/none"),
                base,
                signed: signed.into(),
                patience: Duration::from_millis(300),
            }
        }

        /// VideoLAN's mirrors: `ways` says how each request in turn is answered. Gives the
        /// address and the `Range` each request came with.
        async fn mirrors(dmg: &[u8], ways: &'static [Way]) -> (String, Arc<Mutex<Vec<String>>>) {
            let asked = Arc::new(Mutex::new(Vec::<String>::new()));
            let (dmg, seen) = (dmg.to_vec(), asked.clone());
            let answer = move |Asked(path): Asked<String>, headers: HeaderMap| {
                let right = path == format!("3.0.10/macosx/vlc-3.0.10-{}.dmg", processor());
                assert!(right, "{path}");
                let range = headers.get("range").map(|r| r.to_str().unwrap().to_owned());
                let mut seen = seen.lock().unwrap();
                let way = ways.get(seen.len()).copied().unwrap_or(Way::Gone);
                seen.push(range.clone().unwrap_or_default());
                let from = range.map(|r| r[6..].trim_end_matches('-').parse::<usize>().unwrap());
                let from = from.filter(|_| way != Way::FromTheStart);
                let rest = dmg[from.unwrap_or(0)..].to_vec();
                async move {
                    let status = match from {
                        Some(_) => StatusCode::PARTIAL_CONTENT,
                        None => StatusCode::OK,
                    };
                    match way {
                        Way::Gone => StatusCode::NOT_FOUND.into_response(),
                        Way::Whole | Way::FromTheStart => (status, rest).into_response(),
                        Way::Stuck => {
                            let first = Bytes::from(rest[..1000].to_vec());
                            let some = futures_util::stream::iter([Ok::<_, std::io::Error>(first)]);
                            let some = some.chain(futures_util::stream::pending());
                            (status, Body::from_stream(some)).into_response()
                        }
                    }
                }
            };
            let app = Router::new().route("/{*path}", axum::routing::get(answer));
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            tokio::spawn(async move { axum::serve(listener, app).await });
            (base, asked)
        }

        #[derive(Clone, Copy, PartialEq)]
        enum Way {
            Whole,
            /// Knows nothing of `Range`.
            FromTheStart,
            /// A little, and then nothing more.
            Stuck,
            Gone,
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn a_mirror_brings_it_and_a_slow_one_is_left() {
            let dir = tempfile::tempdir().unwrap();
            let core = core(dir.path()).await;
            let dmg = image(dir.path());
            let ways: [(&[Way], &[&str]); 4] = [
                (&[Way::Whole], &[""]),
                // The next one goes on where the slow one was left.
                (&[Way::Stuck, Way::Whole], &["", "bytes=1000-"]),
                (&[Way::Stuck, Way::FromTheStart], &["", "bytes=1000-"]),
                // No mirror has it: VideoLAN's own server does.
                (&[], &["", "", ""]),
            ];
            for (ways, ranges) in ways {
                let mut from = source(videolan("3.0.10", &dmg, None).await, ANY);
                let (address, asked) = mirrors(&dmg, ways).await;
                from.mirrors = address;
                let done = core.player_install_from(&from, None).await;
                assert_eq!(done.unwrap(), "3.0.10", "{ranges:?}");
                assert_eq!(*asked.lock().unwrap(), ranges);
                core.player_remove().await.unwrap();
            }
        }

        fn left(core: &Core) -> Vec<String> {
            let all = std::fs::read_dir(core.player_home()).into_iter().flatten();
            let mut all: Vec<_> = all
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            all.sort();
            all
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn installs_updates_and_removes() {
            let dir = tempfile::tempdir().unwrap();
            let core = core(dir.path()).await;
            let dmg = image(dir.path());
            assert!(core.player_dir().is_none());
            let mut events = core.subscribe();
            let old = source(videolan("3.0.9", &dmg, None).await, ANY);
            assert_eq!(core.player_install_from(&old, None).await.unwrap(), "3.0.9");
            let engine = core.player_dir().unwrap();
            assert!(engine.join("lib/a.txt").exists() && engine.join("plugins/a.txt").exists());
            let mut steps = vec![];
            while let Ok(e) = events.try_recv() {
                if let CoreEvent::PlayerInstall { step, .. } = e
                    && steps.last() != Some(&step)
                {
                    steps.push(step);
                }
            }
            use InstallStep::*;
            assert_eq!(steps, [Downloading, Checking, Copying, Done]);
            let new = source(videolan("3.0.10", &dmg, None).await, ANY);
            // What a removal left that was cut short is no hindrance.
            std::fs::create_dir_all(core.player_home().join("vlc-3.0.10/lib")).unwrap();
            // An engine that doesn't start isn't installed.
            let broken = Some(PathBuf::from("/usr/bin/false"));
            let e = core.player_install_from(&new, broken).await.unwrap_err();
            assert_eq!(e.to_string(), WONT_START);
            assert_eq!(installed(&core.player_home()).unwrap().1, "3.0.9");
            let works = Some(PathBuf::from("/usr/bin/true"));
            core.player_install_from(&new, works).await.unwrap();
            assert_eq!(left(&core), ["vlc-3.0.10"]);
            let info = core.player_info(false).await;
            assert_eq!(info.installed.as_deref(), Some("3.0.10"));
            assert_eq!((info.on_disk, info.installing), (12, false));
            core.player_remove().await.unwrap();
            assert!(core.player_dir().is_none() && !core.player_home().exists());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn what_is_not_genuine_installs_nothing() {
            let dir = tempfile::tempdir().unwrap();
            let core = core(dir.path()).await;
            let dmg = image(dir.path());
            let old = source(videolan("3.0.9", &dmg, None).await, ANY);
            core.player_install_from(&old, None).await.unwrap();
            let wrong = "0".repeat(64);
            for s in [
                source(videolan("3.0.10", &dmg, Some(&wrong)).await, ANY),
                source(videolan("3.0.10", &dmg, Some("")).await, ANY),
                // The sum is right, but it isn't VideoLAN's signature.
                source(videolan("3.0.10", &dmg, None).await, SIGNED),
            ] {
                let e = core.player_install_from(&s, None).await.unwrap_err();
                assert_eq!(e.to_string(), NOT_GENUINE, "{e:#}");
                assert_eq!(left(&core), ["vlc-3.0.9"]);
            }
            let gone = source("http://127.0.0.1:9".into(), ANY);
            let e = core.player_install_from(&gone, None).await.unwrap_err();
            assert_eq!(e.to_string(), SILENT);
            assert_eq!(left(&core), ["vlc-3.0.9"]);
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn stopped_in_the_middle_leaves_nothing_mounted() {
            let dir = tempfile::tempdir().unwrap();
            image(dir.path());
            // As if ADM had been killed while copying.
            let home = dir.path().join("data/player");
            let mount = home.join("new/mount");
            std::fs::create_dir_all(&mount).unwrap();
            let args = ["attach", "-nobrowse", "-readonly", "-mountpoint"].map(OsStr::new);
            let dmg = dir.path().join("i.dmg");
            let args = args.into_iter().chain([mount.as_os_str(), dmg.as_os_str()]);
            run("/usr/bin/hdiutil", args).unwrap();
            assert!(is_mounted(&mount) && mount.join("VLC.app").exists());
            let _core = core(dir.path()).await;
            let begun = std::time::Instant::now();
            while home.join("new").exists() {
                assert!(begun.elapsed() < Duration::from_secs(20), "it stays");
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }

        /// The real one: `ADM_TEST_PLAYER=<adm-player> cargo test … -- --ignored real_engine`.
        #[tokio::test(flavor = "multi_thread")]
        #[ignore = "downloads VLC from VideoLAN"]
        async fn installs_the_real_engine() {
            let dir = tempfile::tempdir().unwrap();
            let core = core(dir.path()).await;
            let player = std::env::var_os("ADM_TEST_PLAYER").map(PathBuf::from);
            let begun = std::time::Instant::now();
            let version = core.player_install(player).await.unwrap();
            println!("{version} after {:?}", begun.elapsed());
            println!("{:?}", core.player_info(true).await);
            assert!(core.player_dir().unwrap().join("lib/libvlc.dylib").exists());
        }
    }
}
