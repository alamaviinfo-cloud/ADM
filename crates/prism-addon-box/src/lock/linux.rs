//! Linux: a filter for the calls to the kernel (seccomp). Only what the engine needs to go on
//! passes, by name; everything else is refused, also what a later kernel brings. None of what is
//! left can open anything: without a file, a socket or another process to point at, there is
//! nothing for Landlock to forbid as well.

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
mod filter {
    use std::mem::offset_of;
    use std::sync::LazyLock;

    use libc::{
        BPF_ABS, BPF_ALU, BPF_AND, BPF_JEQ, BPF_JGT, BPF_JMP, BPF_JSET, BPF_K, BPF_LD, BPF_RET,
        BPF_W, SECCOMP_RET_ALLOW, SECCOMP_RET_ERRNO, c_long, c_ulong, seccomp_data, sock_filter,
        sock_fprog,
    };

    /// The kind of system the calls have to be for, as the kernel names it (`AUDIT_ARCH_…`). A
    /// PC's kernel also takes calls of 32-bit programs, with other numbers.
    #[cfg(target_arch = "x86_64")]
    const SYSTEM: u32 = 0xC000_003E;
    #[cfg(target_arch = "aarch64")]
    const SYSTEM: u32 = 0xC000_00B7;

    /// The part of a futex call that says what it is to do (`FUTEX_CMD_MASK`).
    const FUTEX_CALL: u32 = 0x7f;

    const REFUSE: u32 = SECCOMP_RET_ERRNO | libc::EPERM as u32;

    /// What passes whatever it is asked with: memory, the time, chance, one's own signals and the
    /// end.
    const FREE: &[c_long] = &[
        libc::SYS_munmap,
        libc::SYS_mremap,
        libc::SYS_madvise,
        libc::SYS_brk,
        libc::SYS_gettimeofday,
        #[cfg(target_arch = "x86_64")]
        libc::SYS_time,
        libc::SYS_getrandom,
        libc::SYS_rt_sigaction,
        libc::SYS_rt_sigprocmask,
        libc::SYS_rt_sigreturn,
        libc::SYS_sigaltstack,
        libc::SYS_restart_syscall,
        libc::SYS_exit,
        libc::SYS_exit_group,
    ];

    const fn step(code: u32, k: u32, yes: u8, no: u8) -> sock_filter {
        sock_filter {
            code: code as u16,
            jt: yes,
            jf: no,
            k,
        }
    }

    /// Takes 32 bits of what the kernel says about a call.
    const fn take(at: usize) -> sock_filter {
        step(BPF_LD | BPF_W | BPF_ABS, at as u32, 0, 0)
    }

    /// The part of an argument that counts: descriptors are numbers of 32 bits, and all the flags
    /// below fit in there. Both systems store it first.
    const fn argument(n: usize) -> sock_filter {
        take(offset_of!(seccomp_data, args) + 8 * n)
    }

    /// Goes on with the next step if it is `k`, else past `skip` of them.
    const fn is(k: u32, skip: u8) -> sock_filter {
        step(BPF_JMP | BPF_JEQ | BPF_K, k, 0, skip)
    }

    const fn end(with: u32) -> sock_filter {
        step(BPF_RET | BPF_K, with, 0, 0)
    }

    /// The filter. Each part is about one call and ends in an answer, so none leads into another.
    fn rules() -> Vec<sock_filter> {
        let mut r = vec![
            take(offset_of!(seccomp_data, arch)),
            step(BPF_JMP | BPF_JEQ | BPF_K, SYSTEM, 1, 0),
            end(REFUSE),
            take(offset_of!(seccomp_data, nr)),
        ];
        // The third kind of call a PC knows (x32) has numbers of its own as well, none of these.
        for call in FREE {
            r.extend([is(*call as u32, 1), end(SECCOMP_RET_ALLOW)]);
        }
        // Reads from ADM and writes to ADM, whatever else may have been left open.
        for (call, file) in [
            (libc::SYS_read, libc::STDIN_FILENO),
            (libc::SYS_write, libc::STDOUT_FILENO),
        ] {
            r.extend([
                is(call as u32, 4),
                argument(0),
                is(file as u32, 1),
                end(SECCOMP_RET_ALLOW),
                end(REFUSE),
            ]);
        }
        // Waits for its own threads. The other things this call can do are of no use here, and holes
        // in the kernel were found in them more than once.
        r.extend([
            is(libc::SYS_futex as u32, 8),
            argument(1),
            step(BPF_ALU | BPF_AND | BPF_K, FUTEX_CALL, 0, 0),
            step(BPF_JMP | BPF_JEQ | BPF_K, libc::FUTEX_WAIT as u32, 3, 0),
            step(BPF_JMP | BPF_JEQ | BPF_K, libc::FUTEX_WAKE as u32, 2, 0),
            step(
                BPF_JMP | BPF_JEQ | BPF_K,
                libc::FUTEX_WAIT_BITSET as u32,
                1,
                0,
            ),
            is(libc::FUTEX_WAKE_BITSET as u32, 1),
            end(SECCOMP_RET_ALLOW),
            end(REFUSE),
        ]);
        // The clocks everybody has; the numbers beyond are those of other processes and of files.
        r.extend([
            is(libc::SYS_clock_gettime as u32, 4),
            argument(0),
            step(BPF_JMP | BPF_JGT | BPF_K, libc::CLOCK_TAI as u32, 1, 0),
            end(SECCOMP_RET_ALLOW),
            end(REFUSE),
        ]);
        // Memory, but no file in it, and none that could be run as a program.
        let any = |k: i32, yes, no| step(BPF_JMP | BPF_JSET | BPF_K, k as u32, yes, no);
        r.extend([
            is(libc::SYS_mmap as u32, 6),
            argument(3),
            any(libc::MAP_ANONYMOUS, 0, 3),
            argument(2),
            any(libc::PROT_EXEC, 1, 0),
            end(SECCOMP_RET_ALLOW),
            end(REFUSE),
            is(libc::SYS_mprotect as u32, 4),
            argument(2),
            any(libc::PROT_EXEC, 1, 0),
            end(SECCOMP_RET_ALLOW),
            end(REFUSE),
        ]);
        r.push(end(REFUSE));
        r
    }

    /// Hands the kernel a filter for every thread of this process.
    fn set(filter: *const sock_fprog) -> c_long {
        // SAFETY: the kernel only reads what `filter` points to, and answers a wrong address.
        unsafe {
            libc::syscall(
                libc::SYS_seccomp,
                libc::SECCOMP_SET_MODE_FILTER,
                libc::SECCOMP_FILTER_FLAG_TSYNC,
                filter,
            )
        }
    }

    /// Whether the kernel has filters: one that does complains about the missing address, one that
    /// doesn't about the question.
    pub fn can_lock() -> bool {
        static CAN: LazyLock<bool> = LazyLock::new(|| {
            let refused = set(std::ptr::null()) == -1;
            refused && std::io::Error::last_os_error().raw_os_error() == Some(libc::EFAULT)
        });
        *CAN
    }

    pub fn lock() -> bool {
        let mut rules = rules();
        let filter = sock_fprog {
            len: rules.len() as u16,
            filter: rules.as_mut_ptr(),
        };
        let (yes, no): (c_ulong, c_ulong) = (1, 0);
        // SAFETY: a flag of this process, which only takes rights away.
        let none_new = unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, yes, no, no, no) } == 0;
        // Above zero it is a thread that couldn't be locked; then none is.
        none_new && set(&filter) == 0
    }
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
pub use filter::{can_lock, lock};

/// Other machines have calls that nobody has looked at.
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
pub fn can_lock() -> bool {
    false
}
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
pub fn lock() -> bool {
    false
}
