//! Locks this process out of the system: no files, no network, no programs, for good. What is
//! open already, the line to ADM, stays.

/// Whether this system has a lock; add-ons with code run only where it has.
pub const fn can_lock() -> bool {
    cfg!(target_os = "macos")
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

#[cfg(not(target_os = "macos"))]
pub fn lock() -> bool {
    false
}
