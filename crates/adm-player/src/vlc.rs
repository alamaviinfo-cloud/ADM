//! VLC's engine, loaded from ADM's tools folder while the program runs. Nothing of it is linked or
//! shipped. The names and types are those of `vlc/libvlc.h`, 3.0.

use std::ffi::{CStr, CString, c_char, c_float, c_int, c_uint, c_void};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, ensure};
use libloading::Library;
use serde::Serialize;

type Ptr = *mut c_void;

/// `libvlc_track_description_t`: a list.
#[repr(C)]
struct Described {
    id: c_int,
    name: *mut c_char,
    next: *mut Described,
}

/// `libvlc_media_slave_type_subtitle`.
const SUBTITLE: c_int = 0;
/// `libvlc_media_slave_type_audio`.
const SOUND: c_int = 1;

/// Plugins, by the beginning of their names, that sending, recording, capturing, effects and discs
/// need, but no film from a file.
#[rustfmt::skip]
const NOT_FOR_FILMS: &[&str] = &[
    "access_", "addons", "adjust", "alphamask", "anaglyph", "antiflicker", "audiobar", "audioscrob",
    "avaudiocapture", "avcapture", "ball", "bluescreen", "bonjour", "canvas", "cdda", "chorus",
    "clone", "colorthres", "compressor", "croppadd", "dcp", "demux_chromecast", "demuxdump",
    "directory", "dmxmus", "dvdread", "dynamicoverlay", "edgedetection", "equalizer", "erase",
    "export", "extract", "file_keystore", "fingerprinter", "flaschen", "folder", "fps", "freeze",
    "ftp", "gain", "gaussianblur", "gestures", "gnutls", "goom", "gradfun", "gradient", "grain",
    "headphone", "hotkeys", "hqdn3d", "invert", "karaoke", "keychain", "logger", "logo", "magnify",
    "marq", "mediadirs", "mirror", "mono", "mosaic", "motion", "mux_", "ncurses", "netsync", "nfs",
    "normvol", "noseek", "nsspeech", "oldmovie", "oldrc", "osx_notif", "param_eq", "podcast",
    "posterize", "psychedelic", "puzzle", "remap", "remoteosd", "ripple", "rist", "rotate", "rss",
    "rtp", "satip", "scene", "screen", "sepia", "sftp", "sharpen", "shm", "smf", "spatializer",
    "stats", "stereo_widen", "stream_out", "transform", "twolame", "udp", "upnp", "vcd", "vhs",
    "visual", "vod_", "wall", "wave", "x26",
];

/// A track's number and name; -1 is "none".
pub type Track = (i32, String);

macro_rules! calls {
    ($($name:ident: fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        /// The functions of libvlc that are used.
        #[allow(non_snake_case)]
        struct Calls { $($name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)* }
        impl Calls {
            /// # Safety
            /// `lib` has to be libvlc 3.0 and stay loaded as long as this is used.
            unsafe fn of(lib: &Library) -> Result<Calls> {
                Ok(Calls { $($name: {
                    let name = concat!("libvlc_", stringify!($name));
                    // SAFETY: the type is the one in VLC's header.
                    *unsafe { lib.get(name.as_bytes()) }.with_context(|| name)?
                },)* })
            }
        }
    };
}

calls! {
    new: fn(c_int, *const *const c_char) -> Ptr;
    get_version: fn() -> *const c_char;
    errmsg: fn() -> *const c_char;
    media_new_location: fn(Ptr, *const c_char) -> Ptr;
    media_add_option: fn(Ptr, *const c_char);
    media_release: fn(Ptr);
    media_player_new: fn(Ptr) -> Ptr;
    media_player_set_media: fn(Ptr, Ptr);
    media_player_set_nsobject: fn(Ptr, Ptr);
    media_player_play: fn(Ptr) -> c_int;
    media_player_set_pause: fn(Ptr, c_int);
    media_player_stop: fn(Ptr);
    media_player_get_state: fn(Ptr) -> c_int;
    media_player_get_time: fn(Ptr) -> i64;
    media_player_set_time: fn(Ptr, i64);
    media_player_get_length: fn(Ptr) -> i64;
    media_player_has_vout: fn(Ptr) -> u32;
    media_player_set_rate: fn(Ptr, c_float) -> c_int;
    media_slaves_add: fn(Ptr, c_int, c_uint, *const c_char) -> c_int;
    media_player_add_slave: fn(Ptr, c_int, *const c_char, bool) -> c_int;
    audio_set_volume: fn(Ptr, c_int) -> c_int;
    audio_set_mute: fn(Ptr, c_int);
    audio_get_track: fn(Ptr) -> c_int;
    audio_set_track: fn(Ptr, c_int) -> c_int;
    audio_get_track_description: fn(Ptr) -> *mut Described;
    video_get_spu: fn(Ptr) -> c_int;
    video_set_spu: fn(Ptr, c_int) -> c_int;
    video_get_spu_description: fn(Ptr) -> *mut Described;
    track_description_list_release: fn(*mut Described);
    video_get_size: fn(Ptr, c_uint, *mut c_uint, *mut c_uint) -> c_int;
}

/// What the engine is doing (`libvlc_state_t`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Nothing,
    Opening,
    Buffering,
    Playing,
    Paused,
    Stopped,
    Ended,
    Error,
}

pub struct Vlc {
    calls: Calls,
    vlc: Ptr,
    player: Ptr,
    // Last: they have to outlive the calls.
    _lib: Library,
    _core: Library,
}

// SAFETY: libvlc may be called from any thread; it has its own locks.
unsafe impl Send for Vlc {}
// SAFETY: as above.
unsafe impl Sync for Vlc {}

impl Vlc {
    /// Loads the engine in `folder`, which has VLC's `lib` and `plugins`.
    pub fn load(folder: &Path) -> Result<Vlc> {
        let lib = folder.join("lib");
        let (core, main) = (lib.join("libvlccore.dylib"), lib.join("libvlc.dylib"));
        for file in [&core, &main, &folder.join("plugins")] {
            ensure!(
                file.exists(),
                "no VLC engine: {} is missing",
                file.display()
            );
        }
        // SAFETY: nothing else runs yet that reads the environment.
        unsafe { std::env::set_var("VLC_PLUGIN_PATH", folder.join("plugins")) };
        // SAFETY: loading VLC's libraries runs their initializers, which is what they are for.
        let (core, main) = unsafe {
            let core = Library::new(&core).context("libvlccore")?;
            (core, Library::new(&main).context("libvlc")?)
        };
        // SAFETY: it is libvlc, and both libraries are kept with the calls.
        let calls = unsafe { Calls::of(&main)? };
        let options = [
            "--no-lua",
            "--no-stats",
            "--no-media-library",
            "--no-metadata-network-access",
            "--no-video-title-show",
            "--no-osd",
            "--no-snapshot-preview",
            "--quiet",
            // What is there comes from this computer's disk, so reading far ahead gains nothing.
            // It would lose a lot: VLC reads on into a place that isn't there yet, far behind
            // the picture, and hears of no jump until that has come (normally 16 MB, or 30 s of
            // a stream, and a jump of less than 16 MB waits for everything on the way).
            "--prefetch-buffer-size=1024",
            "--prefetch-read-size=256",
            "--prefetch-seek-threshold=64",
            "--adaptive-maxbuffer=10000",
        ];
        let options: Vec<CString> = options.iter().map(|o| CString::new(*o).unwrap()).collect();
        let args: Vec<*const c_char> = options.iter().map(|o| o.as_ptr()).collect();
        // SAFETY: valid strings that live through the call.
        let vlc = unsafe { (calls.new)(args.len() as c_int, args.as_ptr()) };
        if vlc.is_null() {
            return Err(anyhow!("VLC's engine didn't start: {}", last_error(&calls)));
        }
        // SAFETY: `vlc` is a running instance.
        let player = unsafe { (calls.media_player_new)(vlc) };
        ensure!(
            !player.is_null(),
            "VLC has no player: {}",
            last_error(&calls)
        );
        Ok(Vlc {
            calls,
            vlc,
            player,
            _lib: main,
            _core: core,
        })
    }

    /// Opens the plugins once that films need. The system looks into each new library the first
    /// time it is opened, a quarter of a second each: better while installing than before the
    /// first film.
    pub fn warm(folder: &Path) -> usize {
        let all = std::fs::read_dir(folder.join("plugins"))
            .into_iter()
            .flatten()
            .flatten();
        let needed: Vec<PathBuf> = all
            .filter(|e| {
                let name = e.file_name().into_string().unwrap_or_default();
                let name = name
                    .strip_prefix("lib")
                    .and_then(|n| n.strip_suffix("_plugin.dylib"));
                name.is_some_and(|n| !NOT_FOR_FILMS.iter().any(|w| n.starts_with(w)))
            })
            .map(|e| e.path())
            .collect();
        let open = |part: &[PathBuf]| {
            let mut open = 0;
            for p in part {
                // SAFETY: VLC's own plugins, which it would open itself.
                if let Ok(lib) = unsafe { Library::new(p) } {
                    open += 1;
                    std::mem::forget(lib);
                }
            }
            open
        };
        let share = needed.len().div_ceil(4).max(1);
        std::thread::scope(|s| {
            let parts = needed.chunks(share).map(|p| s.spawn(move || open(p)));
            let parts: Vec<_> = parts.collect();
            parts.into_iter().map(|p| p.join().unwrap_or(0)).sum()
        })
    }

    pub fn version(&self) -> String {
        // SAFETY: a constant string of the library.
        unsafe { text((self.calls.get_version)()) }
    }

    /// Draws into this `NSView` from the next film on.
    ///
    /// # Safety
    /// `view` has to be an `NSView` that lives as long as this.
    pub unsafe fn draw_into(&self, view: Ptr) {
        // SAFETY: as promised by the caller.
        unsafe { (self.calls.media_player_set_nsobject)(self.player, view) }
    }

    /// Opens the film at this address, and nothing else that it may name. `sound`: the address
    /// of its sound, when that is a file of its own; VLC reads the two side by side.
    pub fn play(
        &self,
        url: &str,
        sound: Option<&str>,
        at_ms: i64,
        subtitles: &[PathBuf],
    ) -> Result<()> {
        let url = CString::new(url)?;
        let sound = sound.map(CString::new).transpose()?;
        let mut options = vec![
            // The film itself, never a list that leads somewhere else.
            CString::new(":no-playlist-autostart")?,
            CString::new(":network-caching=1000")?,
            CString::new(":http-reconnect")?,
            // After a wait for bytes VLC would keep showing the picture seconds behind its time.
            CString::new(":clock-jitter=0")?,
            CString::new(":clock-synchro=0")?,
        ];
        if at_ms > 0 {
            options.push(CString::new(format!(
                ":start-time={:.3}",
                at_ms as f64 / 1000.0
            ))?);
        }
        let subtitles: Vec<CString> = subtitles.iter().filter_map(|p| address(p)).collect();
        // SAFETY: valid strings and live objects; the player keeps its own reference.
        unsafe {
            let media = (self.calls.media_new_location)(self.vlc, url.as_ptr());
            ensure!(!media.is_null(), "{}", last_error(&self.calls));
            for o in &options {
                (self.calls.media_add_option)(media, o.as_ptr());
            }
            if let Some(s) = &sound {
                (self.calls.media_slaves_add)(media, SOUND, 4, s.as_ptr());
            }
            for s in &subtitles {
                (self.calls.media_slaves_add)(media, SUBTITLE, 4, s.as_ptr());
            }
            (self.calls.media_player_set_media)(self.player, media);
            (self.calls.media_release)(media);
            ensure!(
                (self.calls.media_player_play)(self.player) == 0,
                "{}",
                last_error(&self.calls)
            );
        }
        Ok(())
    }

    /// Shows the subtitles of this file.
    pub fn subtitle(&self, file: &Path) {
        if let Some(uri) = address(file) {
            // SAFETY: a valid string and a live player.
            unsafe {
                (self.calls.media_player_add_slave)(self.player, SUBTITLE, uri.as_ptr(), true)
            };
        }
    }

    pub fn volume(&self, percent: i32, muted: bool) {
        // SAFETY: a live player, as below.
        unsafe {
            (self.calls.audio_set_volume)(self.player, percent.clamp(0, 100));
            (self.calls.audio_set_mute)(self.player, muted.into());
        }
    }

    pub fn rate(&self, to: f32) {
        unsafe { (self.calls.media_player_set_rate)(self.player, to.clamp(0.25, 4.0)) };
    }

    pub fn audio(&self) -> (i32, Vec<Track>) {
        // SAFETY: the list is ours until it is given back.
        unsafe {
            let all = self.described((self.calls.audio_get_track_description)(self.player));
            ((self.calls.audio_get_track)(self.player), all)
        }
    }

    pub fn set_audio(&self, id: i32) {
        unsafe { (self.calls.audio_set_track)(self.player, id) };
    }

    pub fn subtitles(&self) -> (i32, Vec<Track>) {
        // SAFETY: the list is ours until it is given back.
        unsafe {
            let all = self.described((self.calls.video_get_spu_description)(self.player));
            ((self.calls.video_get_spu)(self.player), all)
        }
    }

    pub fn set_subtitles(&self, id: i32) {
        unsafe { (self.calls.video_set_spu)(self.player, id) };
    }

    /// # Safety
    /// `list` is null or a list libvlc has just made.
    unsafe fn described(&self, list: *mut Described) -> Vec<Track> {
        let (mut all, mut at) = (Vec::new(), list);
        // SAFETY: each entry is valid until the list is released below, and names are C strings.
        unsafe {
            while let Some(d) = at.as_ref() {
                all.push((d.id, text(d.name)));
                at = d.next;
            }
            if !list.is_null() {
                (self.calls.track_description_list_release)(list);
            }
        }
        all
    }

    /// The picture's size, once there is one.
    pub fn size(&self) -> Option<(u32, u32)> {
        let (mut w, mut h) = (0, 0);
        // SAFETY: two numbers to write into.
        let got = unsafe { (self.calls.video_get_size)(self.player, 0, &mut w, &mut h) };
        (got == 0 && w > 0 && h > 0).then_some((w, h))
    }

    pub fn pause(&self, on: bool) {
        // SAFETY: a live player, as below.
        unsafe { (self.calls.media_player_set_pause)(self.player, on.into()) }
    }

    pub fn stop(&self) {
        unsafe { (self.calls.media_player_stop)(self.player) }
    }

    pub fn state(&self) -> State {
        match unsafe { (self.calls.media_player_get_state)(self.player) } {
            1 => State::Opening,
            2 => State::Buffering,
            3 => State::Playing,
            4 => State::Paused,
            5 => State::Stopped,
            6 => State::Ended,
            7 => State::Error,
            _ => State::Nothing,
        }
    }

    /// Where it is, in milliseconds.
    pub fn time(&self) -> i64 {
        unsafe { (self.calls.media_player_get_time)(self.player) }.max(0)
    }

    pub fn seek(&self, ms: i64) {
        unsafe { (self.calls.media_player_set_time)(self.player, ms) }
    }

    pub fn length(&self) -> i64 {
        unsafe { (self.calls.media_player_get_length)(self.player) }.max(0)
    }

    /// Whether a picture is drawn.
    pub fn shows(&self) -> bool {
        unsafe { (self.calls.media_player_has_vout)(self.player) > 0 }
    }
}

/// `file:///a%20b.srt`.
fn address(file: &Path) -> Option<CString> {
    let mut uri = String::from("file://");
    for b in file.to_str()?.bytes() {
        match b {
            b'/' | b'-' | b'.' | b'_' | b'~' => uri.push(b.into()),
            b if b.is_ascii_alphanumeric() => uri.push(b.into()),
            b => uri.push_str(&format!("%{b:02X}")),
        }
    }
    CString::new(uri).ok()
}

/// # Safety
/// `s` is null or a C string.
unsafe fn text(s: *const c_char) -> String {
    if s.is_null() {
        return String::new();
    }
    // SAFETY: as promised by the caller.
    unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned()
}

fn last_error(calls: &Calls) -> String {
    // SAFETY: null or a string that lives until the next call of this thread.
    unsafe { text((calls.errmsg)()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_without_it_says_so() {
        let dir = std::env::temp_dir();
        let e = Vlc::load(&dir).err().unwrap().to_string();
        assert!(
            e.contains("libvlccore.dylib") && e.contains("no VLC engine"),
            "{e}"
        );
    }

    #[test]
    fn files_become_addresses() {
        let of = |p: &str| address(Path::new(p)).unwrap().into_string().unwrap();
        assert_eq!(of("/a b/ş#%1.srt"), "file:///a%20b/%C5%9F%23%251.srt");
    }

    #[test]
    #[ignore = "needs VLC's engine: ADM_VLC_DIR"]
    fn load_finds_the_engine() {
        let dir = std::env::var("ADM_VLC_DIR").unwrap();
        let vlc = Vlc::load(Path::new(&dir)).unwrap();
        assert!(vlc.version().starts_with("3.0."), "{}", vlc.version());
    }
}
