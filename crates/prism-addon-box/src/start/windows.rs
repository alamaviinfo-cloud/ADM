//! Windows: a process can't give up its rights by itself, so it is started without them.
//!
//! - **An AppContainer with no capabilities.** No network, and nothing of the user's. By itself it
//!   could still read what Windows shows to every app, such as most programs. It is only a name on
//!   its token: Windows' own way to start one leaves a folder and keys behind for it.
//! - **A token that is good for nothing.** The user and all groups in it only count where they are
//!   forbidden something, each access also has to be allowed to "nobody" (`S-1-0-0`), and it has
//!   no privileges.
//! - **A job** that holds one process, so nothing can be started, and that ends with ADM.
//! - **A desktop of its own**, empty and never shown. Windows and their libraries can't start
//!   without one, and on the user's desktop the box could look at the screen.
//! - **Two handles**, the pipes to ADM.
//!
//! With such a token not even the program's own libraries can be read. So its only thread is lent
//! a better one, in the same AppContainer, and gives it back before it reads any line of ADM's:
//! see [`crate::lock`]. Browsers start the processes for their pages in the same way.

use std::ffi::{OsStr, OsString, c_void};
use std::fs::File;
use std::io::{self, Error, ErrorKind};
use std::mem::offset_of;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering};

use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessBasicInformation};
use windows_sys::Win32::Foundation::{
    GENERIC_ALL, HANDLE, HANDLE_FLAG_INHERIT, LocalFree, SetHandleInformation, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::Isolation::DeriveAppContainerSidFromAppContainerName;
use windows_sys::Win32::Security::{
    CreateRestrictedToken, DISABLE_MAX_PRIVILEGE, DuplicateTokenEx, FreeSid, GetTokenInformation,
    LUID_AND_ATTRIBUTES, PSID, SECURITY_ATTRIBUTES, SID_AND_ATTRIBUTES, SecurityImpersonation,
    TOKEN_ALL_ACCESS, TOKEN_GROUPS, TOKEN_INFORMATION_CLASS, TOKEN_PRIVILEGES, TOKEN_USER,
    TokenGroups, TokenImpersonation, TokenPrivileges, TokenUser,
};
use windows_sys::Win32::System::Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory};
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_BASIC_UI_RESTRICTIONS,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOBOBJECTINFOCLASS, JobObjectBasicUIRestrictions,
    JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::StationsAndDesktops::{
    CloseDesktop, CreateDesktopW, GetProcessWindowStation, GetUserObjectInformationW, HDESK,
    UOI_NAME,
};
use windows_sys::Win32::System::SystemServices::{
    JOB_OBJECT_UILIMIT_ALL, SE_GROUP_INTEGRITY, SE_GROUP_LOGON_ID,
};
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW, DETACHED_PROCESS,
    DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetProcessId,
    InitializeProcThreadAttributeList, OpenProcessToken, PEB,
    PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY,
    PROCESS_BASIC_INFORMATION, PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES,
    STARTUPINFOEXW, SetThreadToken, UpdateProcThreadAttribute, WaitForSingleObject,
};
use windows_sys::Win32::System::WindowsProgramming::PROCESS_CREATION_CHILD_PROCESS_RESTRICTED;
use windows_sys::core::BOOL;

use super::Started;

/// The name the box's AppContainer goes by; its identity is made from it.
const NAME: &str = "ADM.AddonBox";
/// How much a pipe holds.
const PIPE: u32 = 64 * 1024;

// From winbase.h: no libraries that programs ask Windows to put into others, no code made while
// it runs, none from the network, and Windows' own libraries before those beside the program
// (the box may not look there).
const NO_EXTENSION_POINTS: u64 = 1 << 32;
const NO_DYNAMIC_CODE: u64 = 1 << 36;
const NO_REMOTE_IMAGES: u64 = 1 << 52;
const SYSTEM_IMAGES_FIRST: u64 = 1 << 60;
const POLICY: u64 = NO_EXTENSION_POINTS | NO_DYNAMIC_CODE | NO_REMOTE_IMAGES | SYSTEM_IMAGES_FIRST;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    /// The same token inside an AppContainer. No call that Windows documents does this without
    /// more around it.
    fn NtCreateLowBoxToken(
        token: *mut HANDLE,
        of: HANDLE,
        access: u32,
        attributes: *const c_void,
        container: PSID,
        capability_count: u32,
        capabilities: *const SID_AND_ATTRIBUTES,
        handle_count: u32,
        handles: *const HANDLE,
    ) -> i32;
}

/// Ends with this value, and with ADM.
pub struct Process {
    process: OwnedHandle,
    job: OwnedHandle,
    _desktop: Desktop,
}

impl Process {
    pub fn id(&self) -> Option<u32> {
        // SAFETY: the handle is open.
        let id = unsafe { GetProcessId(self.process.as_raw_handle()) };
        (id != 0).then_some(id)
    }

    pub fn kill(&mut self) {
        // SAFETY: the handle is open.
        unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) };
    }

    pub fn runs(&mut self) -> bool {
        // SAFETY: the handle is open.
        unsafe { WaitForSingleObject(self.process.as_raw_handle(), 0) == WAIT_TIMEOUT }
    }
}

pub fn start(exe: &Path, args: &[&str]) -> io::Result<Started> {
    let own = handle(|h| {
        // SAFETY: `h` is a place for the handle.
        unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, h) }
    })?;
    let container = Container::new()?;
    let nothing = container.inside(&good_for_nothing(&own)?)?;
    let lent = lent(&own, &container)?;
    let job = job()?;
    let desktop = Desktop::new()?;
    let (stdin, to_box) = pipe(false)?;
    let (stdout, from_box) = pipe(true)?;

    let handles = [to_box.as_raw_handle(), from_box.as_raw_handle()];
    let jobs = [job.as_raw_handle()];
    let mut list = Attributes::new(4)?;
    list.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &handles)?;
    list.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;
    list.set(PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, &POLICY)?;
    list.set(
        PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY,
        &PROCESS_CREATION_CHILD_PROCESS_RESTRICTED,
    )?;

    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let mut folder = root.clone();
    folder.push(r"\System32");
    let mut environment = OsString::from("SystemRoot=");
    environment.push(&root);
    // Ends with an empty one.
    environment.push("\0");
    let (exe_w, folder, environment) = (wide(exe.as_os_str()), wide(&folder), wide(&environment));
    let mut line = command_line(exe, args)?;
    let mut desktop_name = desktop.name.clone();
    let mut with = STARTUPINFOEXW::default();
    with.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    with.StartupInfo.lpDesktop = desktop_name.as_mut_ptr();
    with.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    with.StartupInfo.hStdInput = handles[0];
    with.StartupInfo.hStdOutput = handles[1];
    with.lpAttributeList = list.pointer();
    let mut made = PROCESS_INFORMATION::default();
    // SAFETY: all texts end with a zero, and everything the lists point to outlives the call.
    ok(unsafe {
        CreateProcessAsUserW(
            nothing.as_raw_handle(),
            exe_w.as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            1,
            CREATE_SUSPENDED
                | CREATE_UNICODE_ENVIRONMENT
                | DETACHED_PROCESS
                | EXTENDED_STARTUPINFO_PRESENT,
            environment.as_ptr().cast(),
            folder.as_ptr(),
            &with.StartupInfo,
            &mut made,
        )
    })?;
    // SAFETY: both handles were just made, for this call alone. If anything goes wrong from here
    // on, the process ends with its job.
    let (process, thread) = unsafe {
        (
            OwnedHandle::from_raw_handle(made.hProcess),
            OwnedHandle::from_raw_handle(made.hThread),
        )
    };
    one_reader(&process)?;
    // SAFETY: the handles are open; the thread hasn't run yet.
    unsafe {
        ok(SetThreadToken(
            &thread.as_raw_handle(),
            lent.as_raw_handle(),
        ))?;
        if ResumeThread(thread.as_raw_handle()) == u32::MAX {
            return Err(Error::last_os_error());
        }
    }
    Ok(Started {
        process: Process {
            process,
            job,
            _desktop: desktop,
        },
        stdin: Box::new(tokio::fs::File::from_std(File::from(stdin))),
        stdout: Box::new(tokio::fs::File::from_std(File::from(stdout))),
    })
}

/// Windows reads the libraries of a new program with several threads. Only the first one is lent
/// a token, and what falls to another one can't be found; so there has to be just that one. This
/// is the switch for it, in the block that the new process reads its start from. Windows' own
/// setting for it (`MaxLoaderThreads`) is for the whole computer. If this ever moves, the box
/// doesn't start.
fn one_reader(process: &OwnedHandle) -> io::Result<()> {
    /// `LoaderThreads` in `RTL_USER_PROCESS_PARAMETERS`, the same on all 64-bit systems.
    const THREADS: usize = 0x40c;
    if size_of::<usize>() != 8 {
        return Err(ErrorKind::Unsupported.into());
    }
    let process = process.as_raw_handle();
    let mut about = PROCESS_BASIC_INFORMATION::default();
    let size = size_of_val(&about) as u32;
    let mut block: *const u8 = null();
    // What the block starts with: how large it can get, and how large it is.
    let mut long = [0u32; 2];
    // SAFETY: the process is open and hasn't run yet. All places are as long as said, and a wrong
    // address in the other process is an error, not a crash.
    unsafe {
        let what = ProcessBasicInformation;
        let done =
            NtQueryInformationProcess(process, what, (&raw mut about).cast(), size, null_mut());
        if done < 0 {
            return Err(Error::other(format!(
                "nothing is known of the box: {done:#x}"
            )));
        }
        let read = |at: *const u8, to: *mut c_void, size: usize| {
            ok(ReadProcessMemory(process, at.cast(), to, size, null_mut()))
        };
        let at = about.PebBaseAddress.cast::<u8>();
        let at = at.wrapping_add(offset_of!(PEB, ProcessParameters));
        read(at, (&raw mut block).cast(), size_of_val(&block))?;
        read(block, (&raw mut long).cast(), size_of_val(&long))?;
        if (long[1] as usize) < THREADS + 4 {
            return Err(ErrorKind::Unsupported.into());
        }
        let (at, one) = (block.wrapping_add(THREADS), 1u32);
        ok(WriteProcessMemory(
            process,
            at.cast(),
            (&raw const one).cast(),
            4,
            null_mut(),
        ))
    }
}

fn ok(done: BOOL) -> io::Result<()> {
    if done == 0 {
        return Err(Error::last_os_error());
    }
    Ok(())
}

/// The handle that a call writes to where it is told.
fn handle(call: impl FnOnce(*mut HANDLE) -> BOOL) -> io::Result<OwnedHandle> {
    let mut h = null_mut();
    ok(call(&mut h))?;
    // SAFETY: the call made it, for its caller.
    Ok(unsafe { OwnedHandle::from_raw_handle(h) })
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

/// The program and its words, each in quotes. Words that would need more than that are none of
/// ADM's.
fn command_line(exe: &Path, args: &[&str]) -> io::Result<Vec<u16>> {
    let mut line = OsString::new();
    let words = args.iter().map(OsStr::new);
    for word in std::iter::once(exe.as_os_str()).chain(words) {
        let last = word.encode_wide().last();
        if last == Some(u16::from(b'\\')) || word.encode_wide().any(|c| c == u16::from(b'"')) {
            return Err(ErrorKind::InvalidInput.into());
        }
        if !line.is_empty() {
            line.push(" ");
        }
        line.push("\"");
        line.push(word);
        line.push("\"");
    }
    Ok(wide(&line))
}

/// The end for ADM and the one for the box, which is the only one that is handed on.
fn pipe(box_writes: bool) -> io::Result<(OwnedHandle, OwnedHandle)> {
    let mut write = null_mut();
    let read = handle(|read| {
        // SAFETY: both are places for a handle.
        unsafe { CreatePipe(read, &mut write, null(), PIPE) }
    })?;
    // SAFETY: made by the same call.
    let write = unsafe { OwnedHandle::from_raw_handle(write) };
    let (own, its) = if box_writes {
        (read, write)
    } else {
        (write, read)
    };
    // SAFETY: the handle is open.
    ok(unsafe {
        SetHandleInformation(
            its.as_raw_handle(),
            HANDLE_FLAG_INHERIT,
            HANDLE_FLAG_INHERIT,
        )
    })?;
    Ok((own, its))
}

/// One process, that ends with the handle, and no windows, clipboard or desktop of others.
fn job() -> io::Result<OwnedHandle> {
    // SAFETY: nothing is handed over but zeros.
    let job = unsafe { CreateJobObjectW(null(), null()) };
    if job.is_null() {
        return Err(Error::last_os_error());
    }
    // SAFETY: just made.
    let job = unsafe { OwnedHandle::from_raw_handle(job) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_ACTIVE_PROCESS
        | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
    limits.BasicLimitInformation.ActiveProcessLimit = 1;
    let windows = JOBOBJECT_BASIC_UI_RESTRICTIONS {
        UIRestrictionsClass: JOB_OBJECT_UILIMIT_ALL,
    };
    fn set<T>(job: &OwnedHandle, what: JOBOBJECTINFOCLASS, to: &T) -> io::Result<()> {
        let size = size_of::<T>() as u32;
        // SAFETY: `to` is what `what` asks for, and as long as said.
        ok(unsafe {
            SetInformationJobObject(job.as_raw_handle(), what, (&raw const *to).cast(), size)
        })
    }
    set(&job, JobObjectExtendedLimitInformation, &limits)?;
    set(&job, JobObjectBasicUIRestrictions, &windows)?;
    Ok(job)
}

/// An empty desktop beside the user's.
struct Desktop {
    desktop: HDESK,
    /// As a new process wants it: `station\desktop`.
    name: Vec<u16>,
}

// SAFETY: a handle that is only closed; Windows doesn't mind on which thread.
unsafe impl Send for Desktop {}
unsafe impl Sync for Desktop {}

impl Desktop {
    fn new() -> io::Result<Desktop> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let own = format!("adm-addon-box-{}-{count}", std::process::id());
        // Everybody may use it, also what only has the rights of an app (AC and S-1-15-2-2) and
        // the least trust (LW): it has nothing on it, and its name leads nowhere else.
        let rights = "D:(A;;GA;;;WD)(A;;GA;;;RC)(A;;GA;;;AC)(A;;GA;;;S-1-15-2-2)S:(ML;;NW;;;LW)";
        let mut described = null_mut();
        // SAFETY: the text ends with a zero, `described` is a place for the answer.
        ok(unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide(OsStr::new(rights)).as_ptr(),
                SDDL_REVISION_1,
                &mut described,
                null_mut(),
            )
        })?;
        let with = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: described,
            bInheritHandle: 0,
        };
        let name = wide(OsStr::new(&own));
        // SAFETY: the name ends with a zero, `with` holds until the call is over.
        let desktop =
            unsafe { CreateDesktopW(name.as_ptr(), null(), null(), 0, GENERIC_ALL, &with) };
        let made = if desktop.is_null() {
            Err(Error::last_os_error())
        } else {
            Ok(())
        };
        // SAFETY: Windows made it for this.
        unsafe { LocalFree(described) };
        made?;
        let mut desktop = Desktop {
            desktop,
            name: station()?,
        };
        desktop.name.push(u16::from(b'\\'));
        desktop.name.extend(name);
        Ok(desktop)
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        // SAFETY: made by `new`; it goes when the box on it is gone as well.
        unsafe { CloseDesktop(self.desktop) };
    }
}

/// The name of the station ADM's desktops belong to.
fn station() -> io::Result<Vec<u16>> {
    let mut name = [0u16; 256];
    let mut size = 0;
    let long = size_of_val(&name) as u32;
    // SAFETY: the station is ADM's own, and the place is as long as said.
    ok(unsafe {
        let station = GetProcessWindowStation();
        GetUserObjectInformationW(station, UOI_NAME, name.as_mut_ptr().cast(), long, &mut size)
    })?;
    Ok(name.into_iter().take_while(|c| *c != 0).collect())
}

/// The identity of the box's AppContainer.
struct Container(PSID);

impl Container {
    fn new() -> io::Result<Container> {
        let name = wide(OsStr::new(NAME));
        let mut sid = null_mut();
        // SAFETY: the name ends with a zero, `sid` is a place for the answer.
        let done = unsafe { DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &mut sid) };
        if done < 0 {
            return Err(Error::from_raw_os_error(done));
        }
        Ok(Container(sid))
    }

    /// The same token, only good for what the container may do as well.
    fn inside(&self, token: &OwnedHandle) -> io::Result<OwnedHandle> {
        let (mut inside, token) = (null_mut(), token.as_raw_handle());
        // SAFETY: the token and the container are there, `inside` is a place for the new one, and
        // the lists are empty.
        let done = unsafe {
            let (at, all) = (&mut inside, TOKEN_ALL_ACCESS);
            NtCreateLowBoxToken(at, token, all, null(), self.0, 0, null(), 0, null())
        };
        if done < 0 {
            return Err(Error::other(format!("no token for the box: {done:#x}")));
        }
        // SAFETY: just made.
        Ok(unsafe { OwnedHandle::from_raw_handle(inside) })
    }
}

impl Drop for Container {
    fn drop(&mut self) {
        // SAFETY: Windows made it for this.
        unsafe { FreeSid(self.0) };
    }
}

/// What a token says about itself. It is a structure that points into itself, so it stays here.
fn about(token: &OwnedHandle, what: TOKEN_INFORMATION_CLASS) -> io::Result<Vec<u64>> {
    let token = token.as_raw_handle();
    let mut size = 0;
    // SAFETY: asked for no bytes, it says how many there are; then it gets as many.
    unsafe {
        GetTokenInformation(token, what, null_mut(), 0, &mut size);
        let mut room = vec![0u64; (size as usize).div_ceil(8)];
        ok(GetTokenInformation(
            token,
            what,
            room.as_mut_ptr().cast(),
            size,
            &mut size,
        ))?;
        Ok(room)
    }
}

/// The groups of a token that `is` says yes to, as the calls below want them.
fn groups(of: &[u64], is: impl Fn(u32) -> bool) -> Vec<SID_AND_ATTRIBUTES> {
    // SAFETY: `about(…, TokenGroups)` is a count and as many groups.
    let all: &[SID_AND_ATTRIBUTES] = unsafe {
        let list = of.as_ptr().cast::<TOKEN_GROUPS>();
        std::slice::from_raw_parts(
            (&raw const (*list).Groups).cast(),
            (*list).GroupCount as usize,
        )
    };
    let sid = |g: &SID_AND_ATTRIBUTES| SID_AND_ATTRIBUTES {
        Sid: g.Sid,
        Attributes: 0,
    };
    let all = all.iter().filter(|g| is(g.Attributes));
    all.map(sid).collect()
}

/// ADM's own token without any right, for the process.
fn good_for_nothing(own: &OwnedHandle) -> io::Result<OwnedHandle> {
    let (all, user) = (about(own, TokenGroups)?, about(own, TokenUser)?);
    // The group of this one sign-in can't be taken away; it isn't "nobody" either.
    let fixed = (SE_GROUP_INTEGRITY | SE_GROUP_LOGON_ID) as u32;
    let mut off = groups(&all, |a| a & fixed == 0);
    // SAFETY: `about(…, TokenUser)` is this.
    off.push(unsafe { (*user.as_ptr().cast::<TOKEN_USER>()).User });
    // S-1-0-0, "nobody": revision, one number, no authority, zero.
    let nobody: [u32; 3] = [u32::from_le_bytes([1, 1, 0, 0]), 0, 0];
    let only = [SID_AND_ATTRIBUTES {
        Sid: nobody.as_ptr().cast_mut().cast(),
        Attributes: 0,
    }];
    restricted(own, Less::All, &off, &only)
}

/// What the only thread is lent until it locks itself: the rights of ADM's token that every app
/// has too. It has to be of the same kind as the process' own, or Windows doesn't let it count.
fn lent(own: &OwnedHandle, container: &Container) -> io::Result<OwnedHandle> {
    let (all, user) = (about(own, TokenGroups)?, about(own, TokenUser)?);
    let mut same = groups(&all, |a| a & SE_GROUP_INTEGRITY as u32 == 0);
    // SAFETY: `about(…, TokenUser)` is this.
    same.push(unsafe { (*user.as_ptr().cast::<TOKEN_USER>()).User });
    let same = container.inside(&restricted(own, Less::ButPassing, &[], &same)?)?;
    handle(|h| {
        let (same, level) = (same.as_raw_handle(), SecurityImpersonation);
        // SAFETY: the token is there, `h` is a place for the new one.
        unsafe { DuplicateTokenEx(same, TOKEN_ALL_ACCESS, null(), level, TokenImpersonation, h) }
    })
}

/// `own` without the privileges `less`, with `off` good only for being refused, and `only` as a
/// second question for each access.
fn restricted(
    own: &OwnedHandle,
    less: Less,
    off: &[SID_AND_ATTRIBUTES],
    only: &[SID_AND_ATTRIBUTES],
) -> io::Result<OwnedHandle> {
    let all = about(own, TokenPrivileges)?;
    // SAFETY: `about(…, TokenPrivileges)` is a count and as many privileges.
    let all: &[LUID_AND_ATTRIBUTES] = unsafe {
        let list = all.as_ptr().cast::<TOKEN_PRIVILEGES>();
        let first = (&raw const (*list).Privileges).cast();
        std::slice::from_raw_parts(first, (*list).PrivilegeCount as usize)
    };
    let (flags, gone) = match less {
        Less::All => (0, all),
        Less::ButPassing => (DISABLE_MAX_PRIVILEGE, &all[..0]),
    };
    let (n_off, n_gone, n_only) = (off.len() as u32, gone.len() as u32, only.len() as u32);
    let (off, gone, only) = (off.as_ptr(), gone.as_ptr(), only.as_ptr());
    // SAFETY: the lists are as long as said, and what they point to is held by the caller.
    handle(|h| unsafe {
        let own = own.as_raw_handle();
        CreateRestrictedToken(own, flags, n_off, off, n_gone, gone, n_only, only, h)
    })
}

/// Which privileges a token loses.
enum Less {
    /// Also the one everybody has: to pass through folders one may not open. Without it nothing
    /// that Windows has a name for can be looked up any more, whatever its own rights say; the list
    /// of all pipes has none.
    All,
    ButPassing,
}

/// What a new process gets beside the usual.
struct Attributes(Vec<u64>);

impl Attributes {
    fn new(count: u32) -> io::Result<Attributes> {
        let mut size = 0;
        // SAFETY: asked for no list, it says how long one is; then it gets one as long.
        unsafe {
            InitializeProcThreadAttributeList(null_mut(), count, 0, &mut size);
            let mut list = Attributes(vec![0; size.div_ceil(8)]);
            ok(InitializeProcThreadAttributeList(
                list.pointer(),
                count,
                0,
                &mut size,
            ))?;
            Ok(list)
        }
    }

    fn pointer(&mut self) -> *mut c_void {
        self.0.as_mut_ptr().cast()
    }

    /// `to` has to stay where it is until the process is made.
    fn set<T>(&mut self, what: u32, to: &T) -> io::Result<()> {
        let (at, size) = ((&raw const *to).cast(), size_of::<T>());
        // SAFETY: `to` is what `what` asks for, and as long as said.
        ok(unsafe {
            UpdateProcThreadAttribute(
                self.pointer(),
                0,
                what as usize,
                at,
                size,
                null_mut(),
                null(),
            )
        })
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: `new` gives out only lists that were made.
        unsafe { DeleteProcThreadAttributeList(self.pointer()) };
    }
}
