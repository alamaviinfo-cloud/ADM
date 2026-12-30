//! ADM's film window, a program of its own: when VLC falls over, the downloads go on.
//!
//! `adm-player --engine <VLC's lib and plugins> [--page <folder>] [--check]`; the rest comes from
//! ADM as lines ([`talk`]).

#[cfg(target_os = "macos")]
mod film;
#[cfg(target_os = "macos")]
mod lock;
#[cfg(target_os = "macos")]
mod talk;
#[cfg(target_os = "macos")]
mod vlc;
#[cfg(target_os = "macos")]
mod window;

#[cfg(target_os = "macos")]
fn main() -> anyhow::Result<()> {
    film::run()
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("ADM's film window is only made for the Mac yet");
    std::process::exit(1);
}
