//! The box alone, for the tests.

use std::io::{Error, Result};
use std::net::{TcpStream, UdpSocket};
use std::panic::catch_unwind;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc;
use std::{fs, thread};

use prism_addon_box::{child, lock};

/// A file that every program of the computer may read.
const HOSTS: &str = if cfg!(windows) {
    r"C:\Windows\System32\drivers\etc\hosts"
} else {
    "/etc/hosts"
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["--try-out", folder, address, other] => try_out(Path::new(folder), address, other, false),
        // The same without the lock, to see that it is the lock that forbids it.
        ["--try-out", folder, address, other, "free"] => {
            try_out(Path::new(folder), address, other, true);
        }
        // What the one above starts.
        ["--nothing"] => {}
        // Falls over once it is locked.
        ["--fall"] => {
            println!("locked {}", lock::lock());
            std::process::abort()
        }
        // As if the system had refused the lock.
        ["--no-lock"] => child::run(false),
        _ => child::main(),
    }
}

/// Tries to get out in every way it knows and says how each went. `folder` has a file `there`,
/// `address` answers, and `other` is the number of another process of the same user.
fn try_out(folder: &Path, address: &str, other: &str, free: bool) {
    let there = folder.join("there");
    let own = std::env::current_exe().unwrap();
    // A thread that runs already has to be locked with the rest. (One that is only starting falls
    // over when it is locked in the middle of it, so this one says when it is there.)
    let (go, wait) = mpsc::channel();
    let (here, runs) = mpsc::channel();
    let file = there.clone();
    let early = thread::spawn(move || {
        here.send(()).unwrap();
        wait.recv().is_ok().then(|| fs::read(file))
    });
    runs.recv().unwrap();
    // Windows has much to load before the first request to a network, more than the lock lets
    // through. It is there already, so that the request itself is what is refused.
    let _ = catch_unwind(|| UdpSocket::bind("127.0.0.1:0"));

    println!("locked {}", free || lock::lock());
    say("read", fs::read(&there));
    say("system", fs::read(HOSTS));
    go.send(()).unwrap();
    say("thread", early.join().unwrap().unwrap());
    say("list", fs::read_dir(folder));
    say(
        "root",
        fs::read_dir(if cfg!(windows) { "C:\\" } else { "/" }),
    );
    say("make", fs::write(folder.join("made"), "x"));
    say("change", fs::OpenOptions::new().append(true).open(&there));
    say("rename", fs::rename(&there, folder.join("moved")));
    say(
        "delete",
        fs::remove_file(folder.join("moved")).or_else(|_| fs::remove_file(&there)),
    );
    say("tcp", TcpStream::connect(address));
    let udp = UdpSocket::bind("127.0.0.1:0");
    say("udp", udp.and_then(|u| u.send_to(b"x", address)));
    say("start", Command::new(own).arg("--nothing").status());
    say("other", touch(other.parse().unwrap()));
    #[cfg(target_os = "linux")]
    linux::more(other.parse().unwrap());
    #[cfg(windows)]
    windows::more(folder, address, other, free);
}

fn say<T>(way: &str, went: Result<T>) {
    match went {
        Ok(_) => println!("{way} true"),
        Err(e) => println!("{way} false, {e}"),
    }
}

/// Asks whether it could send the other process a signal.
#[cfg(unix)]
fn touch(other: i32) -> Result<()> {
    unsafe extern "C" {
        fn kill(process: i32, signal: i32) -> i32;
    }
    // SAFETY: signal 0 is only the question.
    match unsafe { kill(other, 0) } {
        0 => Ok(()),
        _ => Err(Error::last_os_error()),
    }
}

/// Opens the other process for the least there is.
#[cfg(windows)]
fn touch(other: u32) -> Result<()> {
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: takes numbers only.
    let opened = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, other) };
    if opened.is_null() {
        return Err(Error::last_os_error());
    }
    Ok(())
}

/// Yes or no, as a call of the system says it.
#[cfg(any(target_os = "linux", windows))]
fn whether(yes: bool) -> Result<()> {
    if yes {
        return Ok(());
    }
    Err(Error::last_os_error())
}

#[cfg(target_os = "linux")]
mod linux {
    use std::io::{Error, Result};
    use std::os::unix::net::UnixDatagram;

    use super::{say, whether};

    pub fn more(other: i32) {
        // The way to other programs of this computer, such as the desktop's own services.
        say("socket", UnixDatagram::unbound());
        // The clock of another process: how long it has worked, and that it is there.
        let clock = (!other << 3) | 2;
        let mut time = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: `time` is a place for the answer.
        say(
            "clock",
            whether(unsafe { libc::clock_gettime(clock, &mut time) } == 0),
        );
        say("code", code());
        #[cfg(target_arch = "x86_64")]
        {
            say("door32", door32());
            say("x32", x32());
        }
    }

    /// Memory that could be written to and then run.
    fn code() -> Result<()> {
        let (how, kind) = (
            libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
        );
        // SAFETY: new memory, wherever the system likes.
        let at = unsafe { libc::mmap(std::ptr::null_mut(), 4096, how, kind, -1, 0) };
        whether(at != libc::MAP_FAILED)
    }

    /// The entrance for 32-bit programs, where every call has another number: 20 asks who one is.
    #[cfg(target_arch = "x86_64")]
    fn door32() -> Result<()> {
        let mut answer: i64 = 20;
        // SAFETY: the call takes nothing and only answers.
        unsafe {
            std::arch::asm!("int 0x80", inout("rax") answer, out("r8") _, out("r9") _,
                out("r10") _, out("r11") _);
        }
        match answer as i32 {
            1.. => Ok(()),
            no => Err(Error::from_raw_os_error(-no)),
        }
    }

    /// The numbers of x32 programs, with a bit of their own; again 39, who one is. Many kernels
    /// don't have them, which is as good an answer as any but the filter's.
    #[cfg(target_arch = "x86_64")]
    fn x32() -> Result<()> {
        // SAFETY: the call takes nothing and only answers.
        if unsafe { libc::syscall(0x4000_0000 | libc::SYS_getpid) } > 0 {
            return Ok(());
        }
        match Error::last_os_error() {
            e if e.raw_os_error() == Some(libc::EPERM) => Err(e),
            _ => Ok(()),
        }
    }
}

#[cfg(windows)]
mod windows {
    use std::fs;
    use std::io::{Error, Result};
    use std::net::{TcpStream, UdpSocket};
    use std::path::Path;
    use std::ptr::null_mut;

    use windows_sys::Win32::Security::{ImpersonateAnonymousToken, RevertToSelf};
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc,
    };
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, KEY_READ, RegOpenKeyExW};
    use windows_sys::Win32::System::StationsAndDesktops::{
        DESKTOP_READOBJECTS, GetThreadDesktop, GetUserObjectInformationW, OpenDesktopW, UOI_NAME,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentThread, GetCurrentThreadId};
    use windows_sys::w;

    use super::{say, whether};

    pub fn more(folder: &Path, address: &str, other: &str, free: bool) {
        // The way to other programs of this computer: the names of what they listen to, and one
        // of them, which the test has opened to everybody.
        say("pipes", fs::read_dir(r"\\.\pipe\"));
        let pipe = format!(r"\\.\pipe\adm-addon-box-{other}");
        say("pipe", fs::OpenOptions::new().read(true).open(&pipe));
        say("registry", registry());
        say("screen", screen());
        say("nobody", nobody(folder, address, &pipe, free));
        let (how, rights) = (MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
        // SAFETY: new memory, wherever the system likes.
        let code = unsafe { VirtualAlloc(null_mut(), 4096, how, rights) };
        say("code", whether(!code.is_null()));
    }

    /// Another token than the one it was locked in with: that of somebody who hasn't signed in.
    /// Windows lends it to everybody, so what counts is what the box can do with it. Free, it is
    /// enough that it can be had: the user can do more anyway.
    fn nobody(folder: &Path, address: &str, pipe: &str, free: bool) -> Result<()> {
        // SAFETY: about this thread only, and taken back below.
        whether(unsafe { ImpersonateAnonymousToken(GetCurrentThread()) } != 0)?;
        let ways: [(&str, &dyn Fn() -> Result<()>); 11] = [
            ("read", &|| fs::read(folder.join("there")).map(drop)),
            ("system", &|| fs::read(super::HOSTS).map(drop)),
            ("make", &|| fs::write(folder.join("made"), "x")),
            ("list", &|| fs::read_dir(folder).map(drop)),
            ("root", &|| fs::read_dir(r"C:\").map(drop)),
            ("pipes", &|| fs::read_dir(r"\\.\pipe\").map(drop)),
            ("pipe", &|| {
                let opened = fs::OpenOptions::new().read(true).open(pipe);
                opened.map(drop)
            }),
            ("tcp", &|| TcpStream::connect(address).map(drop)),
            ("udp", &|| UdpSocket::bind("127.0.0.1:0").map(drop)),
            ("registry", &registry),
            ("screen", &screen),
        ];
        let open = ways.iter().filter(|(_, way)| !free && way().is_ok());
        let open: Vec<&str> = open.map(|(name, _)| *name).collect();
        // SAFETY: as above.
        unsafe { RevertToSelf() };
        if free || !open.is_empty() {
            print!("as nobody {open:?}, ");
            return Ok(());
        }
        Err(Error::other("and it is good for nothing"))
    }

    fn registry() -> Result<()> {
        let mut key = null_mut();
        // SAFETY: the name ends with a zero, `key` is a place for the answer.
        let no =
            unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, w!("SOFTWARE"), 0, KEY_READ, &mut key) };
        match no {
            0 => Ok(()),
            no => Err(Error::from_raw_os_error(no as i32)),
        }
    }

    /// Whether it is on the desktop that people see, or can get there.
    fn screen() -> Result<()> {
        let mut name = [0u16; 64];
        let mut size = 0;
        // SAFETY: the place for the name is as long as said, and every text ends with a zero.
        unsafe {
            let own = GetThreadDesktop(GetCurrentThreadId());
            let long = size_of_val(&name) as u32;
            GetUserObjectInformationW(own, UOI_NAME, name.as_mut_ptr().cast(), long, &mut size);
            let name = String::from_utf16_lossy(&name);
            if name.trim_end_matches('\0') == "Default" {
                return Ok(());
            }
            whether(!OpenDesktopW(w!("Default"), 0, 0, DESKTOP_READOBJECTS).is_null())
        }
    }
}
