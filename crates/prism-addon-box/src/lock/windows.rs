//! Windows: ADM has started this process without rights and lent it some for its start. Here they
//! are given back, and the rest is looked at: a box that somebody started in another way has none
//! of this, and never sees any code.

use std::fs::File;
use std::hash::RandomState;
use std::io;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Security::{
    GetTokenInformation, IsWellKnownSid, RevertToSelf, SID_AND_ATTRIBUTES, TOKEN_GROUPS,
    TOKEN_INFORMATION_CLASS, TokenCapabilities, TokenIsAppContainer, TokenPrivileges,
    TokenRestrictedSids, WinNullSid,
};
use windows_sys::Win32::System::JobObjects::{
    IsProcessInJob, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOBOBJECT_BASIC_LIMIT_INFORMATION,
    JobObjectBasicLimitInformation, QueryInformationJobObject,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// The token that counts for this thread now (`GetCurrentThreadEffectiveToken`).
const TOKEN: HANDLE = -6isize as HANDLE;

pub fn lock() -> bool {
    // Where chance comes from is opened once, when it is first asked for.
    std::hint::black_box(RandomState::new());
    // SAFETY: takes nothing. The lent token is gone with it: nobody here has a handle to it.
    let given_back = unsafe { RevertToSelf() } != 0;
    given_back && has_no_rights().unwrap_or(false) && is_alone().unwrap_or(false) && is_blind()
}

/// Whether it is in an AppContainer without capabilities, only what is open to "nobody" is open
/// to it, and it has no privileges.
fn has_no_rights() -> io::Result<bool> {
    let contained = about(TokenIsAppContainer)?[0] as u32 != 0;
    let capabilities = about(TokenCapabilities)?;
    let only = about(TokenRestrictedSids)?;
    // This list starts with its count as well.
    let privileges = about(TokenPrivileges)?[0] as u32;
    // SAFETY: both are a count and as many groups; the first is only read where there is one.
    unsafe {
        let count = |list: &[u64]| (*list.as_ptr().cast::<TOKEN_GROUPS>()).GroupCount;
        let first = &raw const (*only.as_ptr().cast::<TOKEN_GROUPS>()).Groups;
        let nobody = || IsWellKnownSid((*first.cast::<SID_AND_ATTRIBUTES>()).Sid, WinNullSid) != 0;
        let bare = privileges == 0 && count(&capabilities) == 0;
        Ok(contained && bare && count(&only) == 1 && nobody())
    }
}

/// Whether it is in a job that holds no second process.
fn is_alone() -> io::Result<bool> {
    let (mut held, mut size) = (0, 0);
    let mut limits = JOBOBJECT_BASIC_LIMIT_INFORMATION::default();
    let long = size_of_val(&limits) as u32;
    // SAFETY: the places are as large as said; without a handle it is about this process' job.
    let told = unsafe {
        IsProcessInJob(GetCurrentProcess(), null_mut(), &mut held) != 0
            && held != 0
            && QueryInformationJobObject(
                null_mut(),
                JobObjectBasicLimitInformation,
                (&raw mut limits).cast(),
                long,
                &mut size,
            ) != 0
    };
    let limited = limits.LimitFlags & JOB_OBJECT_LIMIT_ACTIVE_PROCESS != 0;
    Ok(told && limited && limits.ActiveProcessLimit == 1)
}

/// Whether a file that every program may read is out of reach.
fn is_blind() -> bool {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    File::open(format!(r"{root}\System32\ntdll.dll")).is_err()
}

fn about(what: TOKEN_INFORMATION_CLASS) -> io::Result<Vec<u64>> {
    let mut size = 0;
    // SAFETY: asked for no bytes, it says how many there are; then it gets as many, and a few more.
    unsafe {
        GetTokenInformation(TOKEN, what, null_mut(), 0, &mut size);
        let mut room = vec![0u64; (size as usize).div_ceil(8).max(4)];
        if GetTokenInformation(TOKEN, what, room.as_mut_ptr().cast(), size, &mut size) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(room)
    }
}
