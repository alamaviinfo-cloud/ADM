//! A stream (HLS, DASH) that is watched while it comes. VLC gets a list of ADM's own making,
//! with every segment's length, and asks for the segments one by one; each is handed out as soon
//! as it is there. So the film's line and every jump are exact, whatever has arrived.

use std::collections::BTreeSet;
use std::fmt::Write;
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, bail};
use parking_lot::Mutex;
use prism_engine::{DownloadHandle, StreamFiles};

use super::files::{Has, both};
use super::{NOT_YET, Reads, TOO_EARLY};
use crate::manager::{Core, Job};
use crate::model::DownloadItem;

/// The segments of a stream, wherever the download has got to.
pub(crate) struct Stream {
    /// Of the newest run.
    files: Mutex<Arc<StreamFiles>>,
    /// The requests being answered. Only the newest says which place is watched.
    pub turns: Mutex<BTreeSet<u64>>,
}

/// Where a segment is.
pub(crate) enum Segment {
    There(Vec<u8>),
    /// This download brings it.
    Coming(DownloadHandle),
    /// Not now: paused, failed, or between two starts.
    Resting,
    Gone,
}

impl Core {
    /// The running download of a stream.
    fn play_stream_handle(&self, id: &str) -> Option<DownloadHandle> {
        match self.0.state.lock().jobs.get(id) {
            Some(Job::Engine(j)) => Some(j.handle().clone()),
            _ => None,
        }
    }

    pub(super) fn play_stream(&self, item: &DownloadItem) -> Result<Stream> {
        let handle = self.play_stream_handle(&item.id);
        let left = || {
            let resume = item.resume.clone()?;
            StreamFiles::left(&serde_json::from_value(resume).ok()?)
        };
        let files = match &handle {
            // Its list is read, so this is the last word.
            Some(h) if h.stream_changed().is_some() => match h.stream_files() {
                Some(files) => files,
                None => bail!(NOT_YET),
            },
            _ => match left() {
                Some(files) => files,
                None if handle.is_some() => bail!(TOO_EARLY),
                None => bail!(NOT_YET),
            },
        };
        files.watch();
        Ok(Stream {
            files: Mutex::new(files),
            turns: Default::default(),
        })
    }

    /// The stream's files as they are now. A download that was started again has new ones.
    fn play_stream_files(
        &self,
        id: &str,
        s: &Stream,
    ) -> (Arc<StreamFiles>, Option<DownloadHandle>) {
        let handle = self.play_stream_handle(id);
        let mut files = s.files.lock();
        if let Some(new) = handle.as_ref().and_then(DownloadHandle::stream_files)
            && !Arc::ptr_eq(&new, &files)
            && !files.is_whole()
            && new.tracks() == files.tracks()
        {
            new.watch();
            *files = new;
        }
        (files.clone(), handle)
    }

    /// What of the stream can be watched, in milliseconds of the film. `None`: it is gone.
    pub(super) fn play_stream_has(&self, id: &str, s: &Stream) -> Option<Has> {
        let (files, _) = self.play_stream_files(id, s);
        let item = self.item(id).filter(|i| !i.trashed);
        let done = item.as_ref().is_none_or(|i| i.status.is_finished());
        if done && !files.is_whole() {
            return None;
        }
        let there = files.there();
        let tracks = files.tracks().iter().zip(&there);
        let spans = tracks.map(|(t, there)| spans(&t.times(), there));
        let ranges = spans.reduce(|a, b| both(&a, &b)).unwrap_or_default();
        Some(Has {
            ranges,
            size: Some(length(&files)),
            whole: there.iter().flatten().all(|t| *t),
        })
    }

    /// A segment, or how it stands with it. `leads`: this is where the stream is watched;
    /// `tell`: the download hasn't heard of that yet.
    pub(crate) fn play_segment(
        &self,
        id: &str,
        s: &Stream,
        (track, segment): (usize, usize),
        leads: bool,
        tell: bool,
    ) -> std::io::Result<Segment> {
        let (files, handle) = self.play_stream_files(id, s);
        let handle = handle.filter(|h| !h.is_finished());
        if let Some(h) = handle.as_ref().filter(|_| tell) {
            h.watch_stream(Some((track, segment)));
        }
        if let Some(data) = files.read(track, segment)? {
            return Ok(Segment::There(data));
        }
        if let Some(h) = handle.as_ref().filter(|_| leads) {
            h.stream_hungry((track, segment));
        }
        let item = self.item(id).filter(|i| !i.trashed);
        Ok(match (handle, item) {
            (Some(h), Some(_)) => Segment::Coming(h),
            (None, Some(i)) if !i.status.is_finished() => Segment::Resting,
            _ => Segment::Gone,
        })
    }

    /// A new run of the download has read its list. Whoever watches the stream goes on with it.
    pub(crate) fn play_goes_on(&self, id: &str) {
        let open: Vec<_> = self.0.play.sessions.lock().values().cloned().collect();
        for s in open
            .iter()
            .filter(|s| s.item == id && !s.closed.is_cancelled())
        {
            if let Reads::Stream(stream) = &s.reads {
                self.play_stream_files(id, stream);
            }
        }
    }

    pub(super) fn play_leave_stream(&self, id: &str, s: &Stream) {
        let (files, handle) = self.play_stream_files(id, s);
        if let Some(h) = handle {
            h.watch_stream(None);
        }
        files.leave();
    }
}

/// The film's length in milliseconds: its longest track's.
fn length(files: &StreamFiles) -> u64 {
    let ends = files
        .tracks()
        .iter()
        .filter_map(|t| t.times().last().copied());
    ends.max().map_or(0, |l| l.as_millis() as u64)
}

/// The pieces of a track that are there, in milliseconds. `times` has the track's end, too.
fn spans(times: &[Duration], there: &[bool]) -> Vec<Range<u64>> {
    let ms = |t: Duration| t.as_millis() as u64;
    let mut all: Vec<Range<u64>> = Vec::new();
    for (i, _) in there.iter().enumerate().filter(|(_, t)| **t) {
        let (from, to) = (ms(times[i]), ms(times[i + 1]));
        match all.last_mut() {
            Some(last) if last.end == from => last.end = to,
            _ if from == to => {}
            _ => all.push(from..to),
        }
    }
    all
}

impl Stream {
    pub(crate) fn has(&self, track: usize, segment: usize) -> bool {
        let files = self.files.lock();
        let track = files.tracks().get(track);
        track.is_some_and(|t| segment < t.segments.len())
    }

    /// The list called `name`: `film.m3u8`, the whole; `0.m3u8`, `1.m3u8`, a track.
    pub(crate) fn list(&self, name: &str) -> Option<String> {
        let files = self.files.lock();
        let name = name.strip_suffix(".m3u8")?;
        match (name, files.tracks()) {
            ("film", [one]) => Some(track_list(0, &one.segments)),
            ("film", _) => Some(
                "#EXTM3U\n#EXT-X-VERSION:7\n\
                 #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"s\",NAME=\"s\",DEFAULT=YES,AUTOSELECT=YES,URI=\"1.m3u8\"\n\
                 #EXT-X-STREAM-INF:BANDWIDTH=1000000,AUDIO=\"s\"\n0.m3u8\n"
                    .into(),
            ),
            (n, tracks) => {
                let n: usize = n.parse().ok()?;
                Some(track_list(n, &tracks.get(n)?.segments))
            }
        }
    }
}

fn track_list(track: usize, segments: &[prism_engine::StreamSegment]) -> String {
    let longest = segments
        .iter()
        .map(|s| s.length.as_secs_f64().ceil() as u64);
    let mut list = format!(
        "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:{}\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n",
        longest.max().unwrap_or(1).max(1)
    );
    // A header belongs to what follows it, and a break comes before both.
    let mut header = None;
    for (i, s) in segments.iter().enumerate() {
        if s.init {
            header = Some(i);
            continue;
        }
        if s.cut {
            list.push_str("#EXT-X-DISCONTINUITY\n");
        }
        if let Some(h) = header.take() {
            _ = writeln!(list, "#EXT-X-MAP:URI=\"{track}/{h}.seg\"");
        }
        let secs = s.length.as_secs_f64();
        _ = write!(list, "#EXTINF:{secs:.6},\n{track}/{i}.seg\n");
    }
    list.push_str("#EXT-X-ENDLIST\n");
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use prism_engine::StreamSegment;

    fn segment(ms: u64, cut: bool) -> StreamSegment {
        StreamSegment {
            length: Duration::from_millis(ms),
            init: ms == 0,
            cut,
        }
    }

    #[test]
    fn a_list_names_every_segment_with_its_length() {
        let list = track_list(
            1,
            &[
                segment(0, false),
                segment(4004, false),
                segment(0, false),
                segment(2500, true),
            ],
        );
        assert_eq!(
            list,
            "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:5\n#EXT-X-MEDIA-SEQUENCE:0\n\
             #EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-MAP:URI=\"1/0.seg\"\n#EXTINF:4.004000,\n1/1.seg\n\
             #EXT-X-DISCONTINUITY\n#EXT-X-MAP:URI=\"1/2.seg\"\n#EXTINF:2.500000,\n1/3.seg\n\
             #EXT-X-ENDLIST\n"
        );
    }

    #[test]
    fn what_is_there_is_told_in_time() {
        let times: Vec<_> = [0, 0, 6, 12, 18].map(Duration::from_secs).into();
        let only = |there: [bool; 4]| {
            let all = spans(&times, &there);
            (all.len(), all[0].start, all[0].end)
        };
        assert_eq!(only([true, true, true, false]), (1, 0, 12_000));
        assert_eq!(only([true, false, false, true]), (1, 12_000, 18_000));
        assert_eq!(spans(&times, &[true, true, false, true]).len(), 2);
        assert!(spans(&times, &[true, false, false, false]).is_empty());
    }
}
