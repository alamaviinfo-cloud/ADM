//! Locks this process out of the system: no files, no network, no programs, for good. What is
//! open already, the line to ADM, stays.
//!
//! On a Mac and on Linux the process does all of it by itself. Windows has no such thing: there ADM
//! starts the box without any rights ([`crate::start`]), and what is left to do here is to give
//! back the ones it was lent for its start.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

/// Whether this system has a lock; add-ons with code run only where it has.
pub fn can_lock() -> bool {
    #[cfg(target_os = "linux")]
    return linux::can_lock();
    // Windows on ARM would need the same, but nobody has seen it hold there.
    #[cfg(not(target_os = "linux"))]
    cfg!(any(
        target_os = "macos",
        all(windows, target_arch = "x86_64")
    ))
}

/// Whether the lock is on now.
#[cfg(target_os = "macos")]
pub fn lock() -> bool {
    use std::ffi::{c_char, c_int};
    unsafe extern "C" {
        fn sandbox_init(profile: *const c_char, flags: u64, error: *mut *mut c_char) -> c_int;
    }
    let mut error = std::ptr::null_mut();
    // SAFETY: the profile ends with a zero, and `error` lives as long as the call.
    unsafe { sandbox_init(c"(version 1)(deny default)".as_ptr(), 0, &mut error) == 0 }
}

#[cfg(target_os = "linux")]
pub use linux::lock;
#[cfg(windows)]
pub use windows::lock;

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub fn lock() -> bool {
    false
}
