//! Speech to text on this computer: what is said in a video or recording, sentence by sentence.
//!
//! whisper.cpp does the work, through a small Python package in its own environment (see
//! [`crate::pytools`]) with one model file. Both are downloaded when first asked for; after that
//! nothing needs the internet and nothing leaves the computer.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tokio::io::AsyncBufReadExt;
use tokio_util::sync::CancellationToken;

use crate::error::{Result, VideoError};
use crate::model::VideoOptions;
use crate::process::{self, Spawned};
use crate::pytools::PyEnv;
use crate::tools::{self, Http, ProgressFn, Tool};

pub(crate) const ENV: PyEnv = PyEnv {
    tool: Tool::Whisper,
    dir: "speech",
    packages: &["pywhispercpp==1.5.1"],
};

/// large-v3-turbo, packed to 5 bits: close to the best model, and about twelve times faster than
/// the recording on an M4. The small ones get too many words wrong outside English.
const MODEL: &str = "ggml-large-v3-turbo-q5_0.bin";
const MODEL_URL: &str =
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin";
const MODEL_SHA256: &str = "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2";
/// What the first use downloads: the model, Python and the package.
pub const DOWNLOAD_BYTES: u64 = 620_000_000;

const SCRIPT: &str = include_str!("speech.py");

/// One sentence (or a piece of one), in seconds from the start.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpokenLine {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Transcript {
    /// `tr`, `en`, ...
    pub language: String,
    pub lines: Vec<SpokenLine>,
    /// Seconds.
    pub duration: f64,
}

fn model_path(tools_dir: &Path) -> PathBuf {
    tools_dir.join(MODEL)
}

pub(crate) fn ready(tools_dir: &Path) -> bool {
    ENV.ready(tools_dir) && model_path(tools_dir).is_file()
}

pub(crate) async fn install(
    tools_dir: &Path,
    opts: &VideoOptions,
    progress: ProgressFn<'_>,
) -> Result<()> {
    if !ENV.ready(tools_dir) {
        ENV.install(tools_dir, opts, progress).await?;
    }
    let model = model_path(tools_dir);
    if !model.is_file() {
        let tmp = tools::temp_path(tools_dir, "speech-model");
        Http::new(opts)?
            .download_verified(Tool::Whisper, MODEL_URL, &tmp, MODEL_SHA256, progress)
            .await?;
        std::fs::rename(&tmp, &model)?;
    }
    Ok(())
}

/// Runs ffmpeg to the end; stopped with `cancel`.
async fn ffmpeg(exe: &Path, args: &[String], cancel: &CancellationToken) -> Result<()> {
    let mut cmd = process::command(exe);
    cmd.args(["-nostdin", "-hide_banner", "-v", "error", "-y"])
        .args(args);
    let day = std::time::Duration::from_secs(24 * 60 * 60);
    let out = tokio::select! {
        r = process::capture(Tool::Ffmpeg, &mut cmd, day) => r?,
        _ = cancel.cancelled() => return Err(VideoError::Cancelled),
    };
    if out.status.success() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&out.stderr);
    Err(VideoError::ToolFailed {
        tool: Tool::Ffmpeg,
        code: out.status.code(),
        message: text.lines().last().unwrap_or("unknown error").to_string(),
    })
}

/// What is said in `media`. `on_progress`: 0–1.
pub(crate) async fn transcribe(
    tools_dir: &Path,
    ffmpeg_exe: &Path,
    media: &Path,
    on_progress: impl Fn(f64) + Send + Sync,
    cancel: &CancellationToken,
) -> Result<Transcript> {
    let dir = tempfile::Builder::new().prefix("adm-speech-").tempdir()?;
    let wav = dir.path().join("audio.wav");
    let args: Vec<String> = [
        "-i",
        &media.to_string_lossy(),
        "-map",
        "0:a:0",
        "-ac",
        "1",
        "-ar",
        "16000",
        "-c:a",
        "pcm_s16le",
        &wav.to_string_lossy(),
    ]
    .map(String::from)
    .to_vec();
    ffmpeg(ffmpeg_exe, &args, cancel).await?;
    // 16 000 samples a second, two bytes each.
    let duration = std::fs::metadata(&wav)?.len() as f64 / 32_000.0;

    let mut cmd = process::command(&ENV.python(tools_dir));
    cmd.args(["-I", "-c", SCRIPT])
        .arg(model_path(tools_dir))
        .arg(&wav)
        .arg("auto");
    let mut sp = Spawned::spawn(&mut cmd)?;
    let stdout = sp.child.stdout.take().expect("piped");
    let stderr = sp.child.stderr.take().expect("piped");
    // The library writes a lot there: read it, or it stops when the pipe is full.
    let log = tokio::spawn(async move {
        let mut last = String::new();
        let mut lines = tokio::io::BufReader::new(stderr).lines();
        while let Ok(Some(l)) = lines.next_line().await {
            if !l.trim().is_empty() {
                last = l;
            }
        }
        last
    });
    let mut out = Transcript {
        duration,
        ..Default::default()
    };
    let mut done = false;
    let mut lines = tokio::io::BufReader::new(stdout).lines();
    loop {
        let line = tokio::select! {
            l = lines.next_line() => l?,
            _ = cancel.cancelled() => {
                sp.kill_tree().await;
                return Err(VideoError::Cancelled);
            }
        };
        let Some(line) = line else { break };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        if let Some(l) = v.get("language").and_then(|l| l.as_str()) {
            out.language = l.to_string();
        } else if v.get("done").is_some() {
            done = true;
        } else if let Ok(l) = serde_json::from_value::<SpokenLine>(v) {
            if duration > 0.0 {
                on_progress((l.end / duration).clamp(0.0, 1.0));
            }
            add_line(&mut out.lines, l);
        }
    }
    let status = sp.child.wait().await?;
    if !done || !status.success() {
        return Err(VideoError::ToolFailed {
            tool: Tool::Whisper,
            code: status.code(),
            message: log.await.unwrap_or_default(),
        });
    }
    Ok(out)
}

/// Over music and silence the model writes notes ("[Music]") or says the same thing again and
/// again: neither is something to find.
fn add_line(lines: &mut Vec<SpokenLine>, l: SpokenLine) {
    let t = l.text.trim();
    let note = |a, b| t.starts_with(a) && t.ends_with(b);
    if t.is_empty() || note('[', ']') || note('(', ')') || note('*', '*') || t.starts_with('♪') {
        return;
    }
    let repeats = lines.iter().rev().take_while(|p| p.text == t).count();
    if repeats >= 2 {
        return;
    }
    lines.push(SpokenLine {
        text: t.to_string(),
        ..l
    });
}

/// A subtitle file (`.srt`) of the lines.
pub fn srt(lines: &[SpokenLine]) -> String {
    let time = |secs: f64| {
        let ms = (secs.max(0.0) * 1000.0).round() as u64;
        format!(
            "{:02}:{:02}:{:02},{:03}",
            ms / 3_600_000,
            ms / 60_000 % 60,
            ms / 1000 % 60,
            ms % 1000
        )
    };
    lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            format!(
                "{}\n{} --> {}\n{}\n\n",
                i + 1,
                time(l.start),
                time(l.end),
                l.text
            )
        })
        .collect()
}

/// Saves `start`–`end` of a file as a new one. Encoded again, so it starts exactly there and
/// not at the picture the video happens to be able to start from.
pub(crate) async fn clip(
    ffmpeg_exe: &Path,
    media: &Path,
    start: f64,
    end: f64,
    out: &Path,
    cancel: &CancellationToken,
) -> Result<()> {
    let sound_only = crate::media::extension(out) == "m4a";
    let (start_s, len) = (format!("{start:.3}"), format!("{:.3}", end - start));
    let media = media.to_string_lossy();
    let mut args: Vec<&str> = vec!["-ss", &start_s, "-i", &media, "-t", &len];
    if sound_only {
        args.extend(["-vn", "-map", "0:a:0"]);
    } else {
        args.extend([
            "-map", "0:v:0", "-map", "0:a:0?", "-c:v", "libx264", "-preset", "veryfast", "-crf",
            "18", "-pix_fmt", "yuv420p",
        ]);
    }
    args.extend(["-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart"]);
    let mut args: Vec<String> = args.into_iter().map(String::from).collect();
    args.push(out.to_string_lossy().into_owned());
    let res = ffmpeg(ffmpeg_exe, &args, cancel).await;
    if res.is_err() {
        let _ = std::fs::remove_file(out);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(start: f64, end: f64, text: &str) -> SpokenLine {
        SpokenLine {
            start,
            end,
            text: text.into(),
        }
    }

    #[test]
    fn notes_and_endless_repeats_are_left_out() {
        let mut l = Vec::new();
        for t in [
            "[Müzik]",
            "Merhaba.",
            "(gülüşmeler)",
            "♪ la la",
            "Evet.",
            "Evet.",
            "Evet.",
            "Evet.",
            "Bitti.",
        ] {
            add_line(&mut l, line(0.0, 1.0, t));
        }
        let texts: Vec<_> = l.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["Merhaba.", "Evet.", "Evet.", "Bitti."]);
    }

    #[test]
    fn subtitles_have_the_usual_form() {
        assert_eq!(
            srt(&[line(0.0, 3.1, "Merhaba."), line(3661.5, 3662.25, "Son.")]),
            "1\n00:00:00,000 --> 00:00:03,100\nMerhaba.\n\n2\n01:01:01,500 --> 01:01:02,250\nSon.\n\n"
        );
    }
}
