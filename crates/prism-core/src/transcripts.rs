//! "Search inside videos": what is said in the files, written down on this computer
//! (`prism_video::speech`) and kept so every word can be found later.
//!
//! Files are read one after another: the recognizer uses the whole graphics chip.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use parking_lot::Mutex;
use prism_video::media::{self, MediaKind};
use prism_video::speech::{self, SpokenLine};
use prism_video::{CancellationToken, Section, VideoError};
use serde::{Deserialize, Serialize};

pub use crate::db::{SpokenHit, TranscriptInfo};
use crate::events::CoreEvent;
use crate::manager::Core;
use crate::model::{DownloadItem, Status, now_ms};

/// The most sentences one search returns.
const MAX_HITS: usize = 400;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SpeechState {
    /// Waiting for the file before it.
    Queued,
    /// Installing the recognizer (first use) or reading the file.
    Preparing,
    Running,
    Done,
    Failed,
    Cancelled,
}

/// A file being listened to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeechJob {
    pub path: PathBuf,
    pub title: String,
    pub state: SpeechState,
    /// 0–1.
    pub progress: f64,
    pub error: Option<String>,
}

/// Whether the recognizer is there, and what getting it downloads.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeechStatus {
    pub ready: bool,
    pub download_bytes: u64,
}

/// A readable file, as the window lists it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchableFile {
    #[serde(flatten)]
    pub info: TranscriptInfo,
    /// It was moved or deleted outside the app.
    pub missing: bool,
}

#[derive(Default)]
pub(crate) struct SpeechJobs {
    jobs: Mutex<Vec<SpeechJob>>,
    cancels: Mutex<HashMap<PathBuf, CancellationToken>>,
    turn: tokio::sync::Mutex<()>,
}

/// Text as it is compared: small letters without accents, so "ISIK", "ışık" and "isik" find the
/// same sentence. Turkish has two letters i; both become one.
pub fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .filter_map(|c| {
            Some(match c {
                // `İ` in small letters is an i and a dot of its own.
                '\u{307}' => return None,
                'ı' | 'í' | 'ì' | 'î' | 'ï' => 'i',
                'ş' | 'ś' | 'š' => 's',
                'ç' | 'ć' | 'č' => 'c',
                'ğ' => 'g',
                'ö' | 'ó' | 'ò' | 'ô' | 'õ' | 'ø' => 'o',
                'ü' | 'ú' | 'ù' | 'û' | 'ů' => 'u',
                'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ą' => 'a',
                'é' | 'è' | 'ê' | 'ë' | 'ě' | 'ę' => 'e',
                'ñ' | 'ń' | 'ň' => 'n',
                'ý' | 'ÿ' => 'y',
                'ź' | 'ż' | 'ž' => 'z',
                'ř' => 'r',
                'ł' => 'l',
                'ё' => 'е',
                '’' => '\'',
                c => c,
            })
        })
        .collect()
}

fn has_speech(path: &Path) -> bool {
    matches!(
        media::kind_by_name(path),
        MediaKind::Video | MediaKind::Audio
    )
}

impl Core {
    fn speech(&self) -> &SpeechJobs {
        &self.0.speech
    }

    pub fn speech_status(&self) -> SpeechStatus {
        SpeechStatus {
            ready: self.0.video.speech_ready(),
            download_bytes: speech::DOWNLOAD_BYTES,
        }
    }

    pub fn speech_jobs(&self) -> Vec<SpeechJob> {
        self.speech().jobs.lock().clone()
    }

    fn set_speech_job(&self, job: SpeechJob) {
        {
            let mut jobs = self.speech().jobs.lock();
            jobs.retain(|j| j.path != job.path);
            // A failed one stays, with its reason, until it's tried again.
            if !matches!(job.state, SpeechState::Done | SpeechState::Cancelled) {
                jobs.push(job.clone());
            }
        }
        self.emit(CoreEvent::SpeechJob(job));
    }

    /// The finished download a file belongs to.
    fn item_of(&self, path: &Path) -> Option<DownloadItem> {
        let st = self.0.state.lock();
        st.items
            .values()
            .filter(|i| i.status == Status::Completed && i.path() == path)
            .max_by_key(|i| i.finished_at)
            .cloned()
    }

    /// Listens to the files in the background, one by one. Files that can't have speech, and ones
    /// already waiting, are skipped; returns how many were taken.
    pub fn make_searchable(&self, paths: Vec<PathBuf>) -> usize {
        let _rt = crate::rt::enter();
        let mut taken = 0;
        for path in paths {
            if !has_speech(&path) || !path.is_file() {
                continue;
            }
            let cancel = CancellationToken::new();
            {
                let mut cancels = self.speech().cancels.lock();
                if cancels.contains_key(&path) {
                    continue;
                }
                cancels.insert(path.clone(), cancel.clone());
            }
            let title = self
                .item_of(&path)
                .and_then(|i| i.media.and_then(|m| m.title))
                .unwrap_or_else(|| {
                    path.file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default()
                });
            let job = SpeechJob {
                path,
                title,
                state: SpeechState::Queued,
                progress: 0.0,
                error: None,
            };
            self.set_speech_job(job.clone());
            taken += 1;
            let core = self.clone();
            tokio::spawn(async move {
                let turn = tokio::select! {
                    g = core.speech().turn.lock() => Some(g),
                    _ = cancel.cancelled() => None,
                };
                let res = match turn {
                    Some(_turn) => core.listen(&job, &cancel).await,
                    None => Err(VideoError::Cancelled.into()),
                };
                core.speech().cancels.lock().remove(&job.path);
                let cancelled = cancel.is_cancelled();
                core.set_speech_job(match res {
                    Ok(()) => SpeechJob {
                        state: SpeechState::Done,
                        progress: 1.0,
                        ..job
                    },
                    Err(_) if cancelled => SpeechJob {
                        state: SpeechState::Cancelled,
                        ..job
                    },
                    Err(e) => {
                        tracing::warn!("speech in {}: {e:#}", job.path.display());
                        SpeechJob {
                            state: SpeechState::Failed,
                            error: Some(format!("{e:#}")),
                            ..job
                        }
                    }
                });
            });
        }
        taken
    }

    async fn listen(&self, job: &SpeechJob, cancel: &CancellationToken) -> Result<()> {
        self.set_speech_job(SpeechJob {
            state: SpeechState::Preparing,
            ..job.clone()
        });
        tokio::select! {
            r = async {
                self.ensure_ffmpeg().await?;
                self.0
                    .video
                    .ensure_speech(crate::manager::pictures::tools_progress(self))
                    .await
                    .map_err(|e| anyhow!("{e}"))
            } => r?,
            _ = cancel.cancelled() => return Err(VideoError::Cancelled.into()),
        }
        let core = self.clone();
        let running = job.clone();
        let t = self
            .0
            .video
            .transcribe(
                &job.path,
                move |p| {
                    core.set_speech_job(SpeechJob {
                        state: SpeechState::Running,
                        progress: p,
                        ..running.clone()
                    })
                },
                cancel,
            )
            .await?;
        // The file may have been moved in the app meanwhile; the item says where it is.
        self.0.db.save_transcript(
            &TranscriptInfo {
                id: uuid::Uuid::new_v4().simple().to_string(),
                item_id: self.item_of(&job.path).map(|i| i.id),
                path: job.path.clone(),
                title: job.title.clone(),
                language: t.language,
                duration: t.duration,
                created_at: now_ms(),
            },
            &t.lines,
        )?;
        Ok(())
    }

    pub fn speech_cancel(&self, path: &Path) {
        if let Some(c) = self.speech().cancels.lock().get(path) {
            c.cancel();
            return;
        }
        // A failed one: take it off the list.
        self.speech().jobs.lock().retain(|j| j.path != path);
    }

    /// Every finished download that can have speech and hasn't been read yet.
    pub fn unsearched_files(&self) -> Vec<PathBuf> {
        let known: HashSet<PathBuf> = self
            .searchable_files()
            .unwrap_or_default()
            .into_iter()
            .map(|f| f.info.path)
            .collect();
        let mut paths: Vec<PathBuf> = {
            let st = self.0.state.lock();
            st.items
                .values()
                .filter(|i| i.status == Status::Completed && !i.trashed)
                .map(DownloadItem::path)
                .collect()
        };
        paths.retain(|p| has_speech(p) && !known.contains(p) && p.is_file());
        paths.sort();
        paths.dedup();
        paths
    }

    pub fn searchable_files(&self) -> Result<Vec<SearchableFile>> {
        let mut files: Vec<TranscriptInfo> = self.0.db.transcripts()?;
        {
            // A download renamed or moved in the app keeps its words.
            let st = self.0.state.lock();
            for f in &mut files {
                if let Some(i) = f.item_id.as_ref().and_then(|id| st.items.get(id))
                    && i.status == Status::Completed
                {
                    f.path = i.path();
                }
            }
        }
        Ok(files
            .into_iter()
            .map(|info| SearchableFile {
                missing: !info.path.is_file(),
                info,
            })
            .collect())
    }

    fn searchable(&self, id: &str) -> Result<SearchableFile> {
        self.searchable_files()?
            .into_iter()
            .find(|f| f.info.id == id)
            .context("this file is not in the list any more")
    }

    /// The file's address on disk, for the player.
    pub fn searchable_path(&self, id: &str) -> Result<PathBuf> {
        let f = self.searchable(id)?;
        if f.missing {
            return Err(anyhow!("The file isn’t there any more"));
        }
        Ok(f.info.path)
    }

    pub fn spoken_lines(&self, id: &str) -> Result<Vec<SpokenLine>> {
        Ok(self.0.db.transcript_lines(id)?)
    }

    /// Sentences with every word of `query` in them.
    pub fn search_spoken(&self, query: &str) -> Result<Vec<SpokenHit>> {
        let words: Vec<String> = fold(query).split_whitespace().map(str::to_string).collect();
        Ok(self.0.db.search_spoken(&words, MAX_HITS)?)
    }

    pub fn forget_transcript(&self, id: &str) -> Result<()> {
        Ok(self.0.db.delete_transcript(id)?)
    }

    /// Writes the sentences next to the file as subtitles.
    pub fn save_subtitles(&self, id: &str) -> Result<PathBuf> {
        let path = self.searchable_path(id)?;
        let out = media::unique_path(path.with_extension("srt"), |_| false);
        std::fs::write(&out, speech::srt(&self.spoken_lines(id)?))?;
        Ok(out)
    }

    /// Saves a part of the file next to it.
    pub async fn save_spoken_clip(&self, id: &str, start: f64, end: f64) -> Result<PathBuf> {
        let f = self.searchable(id)?;
        let path = self.searchable_path(id)?;
        let part = Section::new(start.max(0.0), end.min(f.info.duration.max(start)));
        // Also a place that is no number.
        if part.length().is_nan() || part.length() <= 0.2 {
            return Err(anyhow!("the part is too short"));
        }
        self.ensure_ffmpeg().await?;
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let ext = if media::kind_by_name(&path) == MediaKind::Audio {
            "m4a"
        } else {
            "mp4"
        };
        let out = media::unique_path(
            path.with_file_name(format!("{stem}{}.{ext}", part.file_suffix())),
            |_| false,
        );
        self.0
            .video
            .save_clip(&path, part.start, part.end, &out, &CancellationToken::new())
            .await?;
        Ok(out)
    }

    /// Settings › "Make new videos searchable": called when a download has finished.
    pub(crate) fn listen_to_new(&self, item: &DownloadItem) {
        if self.settings().video.auto_transcribe {
            self.make_searchable(vec![item.path()]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    #[test]
    fn letters_are_compared_without_accents_and_case() {
        assert_eq!(fold("IŞIK"), fold("ışık"));
        assert_eq!(fold("İstanbul"), "istanbul");
        assert_eq!(fold("ISTANBUL"), "istanbul");
        assert_eq!(fold("Çığ Öğün Üşümek"), "cig ogun usumek");
        assert_eq!(fold("Café"), "cafe");
    }

    #[test]
    fn sentences_are_found_and_replaced() {
        let db = Db::open_in_memory().unwrap();
        let info = |id: &str, path: &str, at| TranscriptInfo {
            id: id.into(),
            path: path.into(),
            title: id.into(),
            created_at: at,
            ..Default::default()
        };
        let line = |s: f64, t: &str| SpokenLine {
            start: s,
            end: s + 2.0,
            text: t.into(),
        };
        db.save_transcript(
            &info("a", "/a.mp4", 1),
            &[
                line(0.0, "Yeni bütçeyi anlatacağım."),
                line(3.0, "Giderler %10 arttı."),
            ],
        )
        .unwrap();
        db.save_transcript(&info("b", "/b.mp4", 2), &[line(1.0, "Bütçe hazır.")])
            .unwrap();
        let find = |q: &str| {
            let words: Vec<String> = fold(q).split_whitespace().map(String::from).collect();
            db.search_spoken(&words, 10).unwrap()
        };
        let hits = find("BÜTÇE");
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].id, "b", "newest file first");
        assert_eq!(find("anlat butce").len(), 1, "every word, in any order");
        assert_eq!(find("10%").len(), 0, "a percent sign is only itself");
        assert_eq!(find("%10").len(), 1);
        assert!(find("").is_empty());
        // The same file read again.
        db.save_transcript(&info("c", "/a.mp4", 3), &[line(0.0, "Başka bir şey.")])
            .unwrap();
        assert_eq!(find("bütçe").len(), 1);
        assert_eq!(db.transcripts().unwrap().len(), 2);
        db.delete_transcript("c").unwrap();
        assert!(find("başka").is_empty());
    }
}
