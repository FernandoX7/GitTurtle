//! GitTurtle's Linux PDF helper process (its entry, self-confinement and
//! seccomp allow-list) and the client that runs it.
//!
//! The app binary becomes the helper only when started with exactly
//! `--gitturtle-pdf-helper <protocol version> <parent pid>`: [`run_if_requested`]
//! is the first statement of `main`. The helper confines itself before it
//! reads a byte, then serves one request with
//! `gitturtle_preview::pdf_helper::serve` and exits; hayro never runs in the
//! app process. `Client::render` starts one helper per page from
//! `/proc/self/exe`, at most two across the app, and kills and reaps it on the
//! calling thread at the deadline, when the caller's check fails, or when its
//! reply exceeds the request's cap. `Runner` does that for every request:
//! the image client (`crate::image_helper`) shares it, with the same helper,
//! deadline and two slots. The contract is section 6 of the
//! [architecture review](../../docs/development/2026-11-02-linux-pdf-pages-architecture.md).
//!
//! The module depends only on std, `libc`, `rustix`, `anyhow`, and
//! `gitturtle-preview`, and is exposed from `gitturtle-helper` so
//! `crates/app/tests/pdf_helper.rs` and `crates/app/tests/pdf_pages_bench.rs`
//! drive the filter and the real binary directly without recompiling it.

#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
mod linux {
    use std::ffi::{OsStr, OsString};
    use std::fmt;
    use std::fs::File;
    use std::hash::RandomState;
    use std::io::{self, Read, Write};
    use std::mem::ManuallyDrop;
    use std::os::fd::{AsFd, BorrowedFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
    #[cfg(any(test, feature = "test-support"))]
    use std::sync::atomic::AtomicUsize;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Condvar, Mutex, PoisonError};
    use std::time::{Duration, Instant};

    use gitturtle_preview::pdf_helper::{
        ErrorKind, MAX_REPLY_BYTES, MAX_REQUEST_BYTES, MAX_SEARCH_REPLY_BYTES, PROTOCOL_VERSION,
        PageReply, encode_request, encode_search_request, read_reply, read_search_reply, serve,
        serve_buffer,
    };
    use rustix::event::{PollFd, PollFlags, Timespec};
    use rustix::fs::{FileType, MemfdFlags, OFlags, SealFlags, SeekFrom};
    use rustix::process::{DumpableBehavior, Pid, PidfdFlags, Resource, Rlimit, Signal};

    /// The first argument that makes this binary the helper.
    pub const HELPER_FLAG: &str = "--gitturtle-pdf-helper";

    /// The helper's fixed exit codes, besides 0 once the reply is written. Every
    /// code but [`exit::REPLY`] means the helper stopped before reading input.
    pub mod exit {
        /// The version or parent pid argument is malformed or another version.
        pub const ARGUMENTS: i32 = 120;
        /// The parent-death signal is unset, or the parent is not the one named.
        pub const PARENT: i32 = 121;
        /// A process setting, descriptor or resource limit could not be applied.
        pub const SETUP: i32 = 122;
        /// seccomp is unavailable or refused the filter: confinement unavailable.
        pub const CONFINEMENT: i32 = 123;
        /// Writing the reply failed.
        pub const REPLY: i32 = 124;
    }

    const MIB: u64 = 1024 * 1024;
    /// The helper's resource limits as (resource, soft, hard). A limit already
    /// lower stays: the helper only ever tightens one.
    const LIMITS: [(Resource, u64, u64); 8] = [
        (Resource::Core, 0, 0),
        (Resource::Fsize, 0, 0),
        (Resource::Nproc, 0, 0),
        (Resource::Nofile, 3, 3),
        // `RLIMIT_DATA` does not count the stack.
        (Resource::Stack, 8 * MIB, 8 * MIB),
        // The client stops the helper at 10 s of wall-clock time first.
        (Resource::Cpu, 10, 11),
        (Resource::Data, 1024 * MIB, 1024 * MIB),
        // A backstop above the address space the helper starts with.
        (Resource::As, 2048 * MIB, 2048 * MIB),
    ];
    /// The helper's own wall-clock backstop, after the client's 10 s kill and the
    /// 11 s CPU limit.
    const ALARM_SECONDS: u32 = 12;

    /// Runs this process as the PDF helper when it was started with exactly
    /// [`HELPER_FLAG`], the protocol version and the parent's pid, and never
    /// returns then. Any other arguments return at once, so a repository path is
    /// never taken for a helper request.
    pub fn run_if_requested() {
        let mut arguments = std::env::args_os();
        if arguments.len() != 4 || arguments.nth(1).as_deref() != Some(OsStr::new(HELPER_FLAG)) {
            return;
        }
        let version = arguments.next();
        let parent = arguments.next().as_deref().and_then(parent_pid);
        let code = match parent {
            Some(parent)
                if version.as_deref() == Some(OsStr::new(&PROTOCOL_VERSION.to_string())) =>
            {
                run_helper(parent)
            }
            _ => exit::ARGUMENTS,
        };
        // SAFETY: ends the process without destructors, which may make calls the
        // filter refuses.
        unsafe { libc::_exit(code) }
    }

    /// ASCII decimal without a sign or leading zero, in 1..=`i32::MAX`.
    fn parent_pid(argument: &OsStr) -> Option<Pid> {
        let digits = argument.as_bytes();
        if digits.is_empty()
            || digits.len() > 10
            || digits[0] == b'0'
            || !digits.iter().all(u8::is_ascii_digit)
        {
            return None;
        }
        let value: u64 = std::str::from_utf8(digits).ok()?.parse().ok()?;
        let raw = i32::try_from(value).ok()?;
        Pid::from_raw(raw)
    }

    /// Read-only `mmap` of a fully sealed `memfd` passed on fd 0. Has no `Drop`
    /// implementation because the helper exits immediately via `libc::_exit`,
    /// ensuring zero `munmap` syscalls under seccomp.
    struct MappedInput {
        ptr: *const u8,
        len: usize,
    }

    // SAFETY: Points to an immutable `PROT_READ` mapping of a `memfd` sealed with
    // `F_SEAL_WRITE | F_SEAL_SHRINK | F_SEAL_GROW | F_SEAL_SEAL` that stays mapped
    // for the entire lifetime of the single-request helper process.
    unsafe impl Send for MappedInput {}
    // SAFETY: Shared references only read immutable sealed bytes mapped `PROT_READ`.
    unsafe impl Sync for MappedInput {}

    impl AsRef<[u8]> for MappedInput {
        fn as_ref(&self) -> &[u8] {
            // SAFETY: `ptr` is a valid non-null `PROT_READ` mapping of `len` bytes
            // whose backing `memfd` was verified sealed against mutation or resize.
            unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
        }
    }

    const REQUIRED_MEMFD_SEALS: SealFlags = SealFlags::WRITE
        .union(SealFlags::SHRINK)
        .union(SealFlags::GROW)
        .union(SealFlags::SEAL);

    /// Maps fd 0 read-only before seccomp is installed ONLY when fd 0 is a regular
    /// file within [`MAX_REQUEST_BYTES`] carrying all four immutability seals.
    /// Pipes and unsealed files return `None` and use the plain `read()` path.
    fn map_sealed_stdin() -> Option<MappedInput> {
        let stdin = rustix::stdio::stdin();
        // Verify immutability seals FIRST so the size read from `fstat` cannot
        // race with a concurrent resize or write before `mmap`.
        let seals = rustix::fs::fcntl_get_seals(stdin).ok()?;
        if !seals.contains(REQUIRED_MEMFD_SEALS) {
            return None;
        }
        let stat = rustix::fs::fstat(stdin).ok()?;
        if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
            return None;
        }
        let len = usize::try_from(stat.st_size).ok()?;
        if len == 0 || len > MAX_REQUEST_BYTES {
            return None;
        }
        // SAFETY: `len > 0` and fd 0 is verified regular and fully sealed; no
        // untrusted bytes are read until after seccomp is installed.
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ,
                libc::MAP_PRIVATE,
                0,
                0,
            )
        };
        if ptr == libc::MAP_FAILED || ptr.is_null() {
            return None;
        }
        Some(MappedInput {
            ptr: ptr.cast::<u8>(),
            len,
        })
    }

    fn run_helper(parent: Pid) -> i32 {
        let mapped = match confine(parent) {
            Ok(mapped) => mapped,
            Err(code) => return code,
        };
        // (k) The request comes only from fd 0 (either pre-mapped sealed memfd or
        // plain pipe reads) and the reply goes only to fd 1.
        // SAFETY: fds 0 and 1 stay open for the life of the process and are
        // never closed through these handles.
        let (input, output) = unsafe {
            (
                ManuallyDrop::new(File::from_raw_fd(0)),
                ManuallyDrop::new(File::from_raw_fd(1)),
            )
        };
        let result = match mapped {
            Some(mapped) => serve_buffer(mapped, &*output),
            None => serve(&*input, &*output),
        };
        match result {
            Ok(()) => 0,
            Err(_) => exit::REPLY,
        }
    }

    /// Section 6's steps (a), (e), (b) to (d), then (f) to (j), before the first
    /// input byte. Every failure is a fixed exit code; only the OOM score is
    /// best effort.
    fn confine(parent: Pid) -> Result<Option<MappedInput>, i32> {
        // (a) Die with the spawning thread, and only for the parent named.
        if rustix::process::set_parent_process_death_signal(Some(Signal::KILL)).is_err()
            || rustix::process::getppid() != Some(parent)
        {
            return Err(exit::PARENT);
        }
        // (e) The kernel picks the helper first when memory runs out. It comes
        // before (b): once the process is not dumpable, the file belongs to root
        // and the write fails.
        let _ = std::fs::write("/proc/self/oom_score_adj", "1000");
        // (b) No core file or ptrace by the same user; a recognizable name.
        if rustix::process::set_dumpable_behavior(DumpableBehavior::NotDumpable).is_err()
            || rustix::thread::set_name(c"gitturtle-pdf").is_err()
        {
            return Err(exit::SETUP);
        }
        // SAFETY: signal disposition resets on the single-threaded helper with
        // valid pointers to locals.
        unsafe {
            // (c) Ignored dispositions survive exec: the time limits must kill.
            for (signal, action) in [
                (libc::SIGALRM, libc::SIG_DFL),
                (libc::SIGXCPU, libc::SIG_DFL),
                (libc::SIGXFSZ, libc::SIG_IGN),
            ] {
                if libc::signal(signal, action) == libc::SIG_ERR {
                    return Err(exit::SETUP);
                }
            }
            let mut unblocked: libc::sigset_t = std::mem::zeroed();
            if libc::sigemptyset(&mut unblocked) != 0
                || libc::sigprocmask(libc::SIG_SETMASK, &unblocked, std::ptr::null_mut()) != 0
            {
                return Err(exit::SETUP);
            }
            // (d)
            libc::alarm(ALARM_SECONDS);
        }
        close_inherited()?;
        // Preload optional libdav1d.so.7 before lowering RLIMIT_NOFILE to 3 and
        // installing seccomp; absence is non-fatal so PDF/JP2/mesh continue working.
        gitturtle_preview::preload_libdav1d();
        for (resource, soft, hard) in LIMITS {
            tighten(resource, soft, hard)?;
        }
        prepare_runtime();
        let mapped = map_sealed_stdin();
        // (i) Prevent privilege escalation before installing seccomp.
        if rustix::thread::set_no_new_privs(true).is_err() {
            return Err(exit::SETUP);
        }
        // (j)
        Filter::new().install().map_err(|_| exit::CONFINEMENT)?;
        Ok(mapped)
    }

    /// (f) Closes every descriptor above 2 the helper inherited.
    fn close_inherited() -> Result<(), i32> {
        // SAFETY: the raw call, since glibc's wrapper needs 2.34; nothing in this
        // process uses a descriptor above 2.
        if unsafe { libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, 0u32) } == 0 {
            return Ok(());
        }
        if !should_fallback_from_close_range(io::Error::last_os_error().raw_os_error()) {
            return Err(exit::SETUP);
        }
        let listed: Vec<libc::c_int> = std::fs::read_dir("/proc/self/fd")
            .map_err(|_| exit::SETUP)?
            .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
            .filter(|&fd| fd > 2)
            .collect();
        for fd in listed {
            // SAFETY: as above; the listing's own descriptor is already closed.
            unsafe { libc::close(fd) };
        }
        Ok(())
    }

    /// Returns whether a failed `SYS_close_range` should fall back to scanning
    /// `/proc/self/fd` (older kernels return `ENOSYS`; container/Flatpak seccomp
    /// profiles often deny `close_range` with `EPERM`).
    fn should_fallback_from_close_range(raw_errno: Option<i32>) -> bool {
        matches!(raw_errno, Some(libc::ENOSYS | libc::EPERM))
    }

    /// (g) Lowers `resource` to `soft` and `hard`, keeping a lower current value.
    fn tighten(resource: Resource, soft: u64, hard: u64) -> Result<(), i32> {
        let raw = match resource {
            Resource::Core => libc::RLIMIT_CORE,
            Resource::Fsize => libc::RLIMIT_FSIZE,
            Resource::Nproc => libc::RLIMIT_NPROC,
            Resource::Nofile => libc::RLIMIT_NOFILE,
            Resource::Stack => libc::RLIMIT_STACK,
            Resource::Cpu => libc::RLIMIT_CPU,
            Resource::Data => libc::RLIMIT_DATA,
            Resource::As => libc::RLIMIT_AS,
            _ => return Err(exit::SETUP),
        };
        let mut current = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: `current` is an initialized rlimit struct; checking the return
        // value explicitly ensures an outer seccomp EPERM/ENOSYS fails closed with
        // `exit::SETUP` rather than assuming `prlimit64` is infallible.
        if unsafe { libc::getrlimit(raw, &mut current) } != 0 {
            return Err(exit::SETUP);
        }
        let current_max = (current.rlim_max != libc::RLIM_INFINITY).then_some(current.rlim_max);
        let current_cur = (current.rlim_cur != libc::RLIM_INFINITY).then_some(current.rlim_cur);
        let lowered_hard = current_max.map_or(hard, |max| hard.min(max));
        let lowered_soft = current_cur
            .map_or(soft, |cur| soft.min(cur))
            .min(lowered_hard);
        let limit = Rlimit {
            current: Some(lowered_soft),
            // Soft equals hard except where the targets differ (CPU time).
            maximum: Some(if soft == hard {
                lowered_soft
            } else {
                lowered_hard
            }),
        };
        rustix::process::setrlimit(resource, limit).map_err(|_| exit::SETUP)
    }

    /// (h) Sets up, before the filter, what the runtime would otherwise set up
    /// lazily with calls the filter refuses.
    fn prepare_runtime() {
        // A panic message would go to fd 2; hayro's panics become error kinds.
        std::panic::set_hook(Box::new(|_| {}));
        let _ = RandomState::new();
        #[cfg(target_arch = "aarch64")]
        let _ = std::arch::is_aarch64_feature_detected!("neon");
        #[cfg(target_arch = "x86_64")]
        let _ = std::arch::is_x86_feature_detected!("avx2");
    }

    /// seccomp's `AUDIT_ARCH_*` value for this build's architecture; any other
    /// is killed. x32 calls carry the x86-64 value with bit 30 set in their
    /// number, which no rule matches.
    #[cfg(target_arch = "aarch64")]
    const AUDIT_ARCH: u32 = 0xC000_00B7;
    #[cfg(target_arch = "x86_64")]
    const AUDIT_ARCH: u32 = 0xC000_003E;

    /// Offsets into the kernel's `struct seccomp_data`.
    const SYSCALL_NUMBER: u32 = 0;
    const SYSCALL_ARCH: u32 = 4;

    /// The low 32-bit word of argument `index`; both architectures are little-endian.
    const fn argument(index: u32) -> u32 {
        16 + 8 * index
    }

    const LOAD: u16 = (libc::BPF_LD | libc::BPF_W | libc::BPF_ABS) as u16;
    const RETURN: u16 = (libc::BPF_RET | libc::BPF_K) as u16;
    const EQUALS: u16 = (libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K) as u16;
    const HAS_BITS: u16 = (libc::BPF_JMP | libc::BPF_JSET | libc::BPF_K) as u16;
    const JUMP: u16 = (libc::BPF_JMP | libc::BPF_JA) as u16;

    /// A condition on one argument of an allowed call.
    #[derive(Clone, Copy)]
    enum Check {
        /// The argument is one of these values.
        OneOf(u32, &'static [u32]),
        /// The argument is the confined process's own pid, set by [`Filter::install`].
        OwnPid(u32),
        /// The argument has none of these bits.
        Without(u32, u32),
        /// The argument has this bit.
        With(u32, u32),
    }

    impl Check {
        fn length(self) -> usize {
            match self {
                Self::OneOf(_, values) => values.len() + 2,
                Self::OwnPid(_) | Self::Without(..) | Self::With(..) => 2,
            }
        }
    }

    const PROT_EXEC: u32 = libc::PROT_EXEC as u32;
    const MAP_ANONYMOUS: u32 = libc::MAP_ANONYMOUS as u32;
    const SIGABRT: u32 = libc::SIGABRT as u32;

    /// Every call the confined helper may make; anything else kills the process.
    /// It reads its request on fd 0, writes the reply on fd 1 (fd 2 is
    /// `/dev/null`, where an allocation failure reports itself), allocates
    /// memory that is never executable, and can only abort itself.
    const ALLOWED: &[(libc::c_long, &[Check])] = &[
        (libc::SYS_read, &[Check::OneOf(0, &[0])]),
        (libc::SYS_write, &[Check::OneOf(0, &[1, 2])]),
        (libc::SYS_close, &[]),
        (
            libc::SYS_mmap,
            &[Check::Without(2, PROT_EXEC), Check::With(3, MAP_ANONYMOUS)],
        ),
        (libc::SYS_mprotect, &[Check::Without(2, PROT_EXEC)]),
        (libc::SYS_munmap, &[]),
        (libc::SYS_mremap, &[]),
        (libc::SYS_brk, &[]),
        (libc::SYS_madvise, &[]),
        (libc::SYS_futex, &[]),
        (libc::SYS_getrandom, &[]),
        (libc::SYS_clock_gettime, &[]),
        (libc::SYS_rt_sigreturn, &[]),
        (libc::SYS_rt_sigprocmask, &[]),
        (libc::SYS_sigaltstack, &[]),
        (libc::SYS_restart_syscall, &[]),
        // Rust's stack-overflow handler and `abort` reset these three.
        (
            libc::SYS_rt_sigaction,
            &[Check::OneOf(
                0,
                &[SIGABRT, libc::SIGBUS as u32, libc::SIGSEGV as u32],
            )],
        ),
        (libc::SYS_getpid, &[]),
        (libc::SYS_gettid, &[]),
        (
            libc::SYS_tgkill,
            &[Check::OwnPid(0), Check::OneOf(2, &[SIGABRT])],
        ),
        (libc::SYS_exit, &[]),
        (libc::SYS_exit_group, &[]),
    ];

    /// The helper's seccomp program: the architecture check, then [`ALLOWED`].
    pub struct Filter {
        program: Vec<libc::sock_filter>,
        /// Instructions that compare with the installing process's pid.
        own_pid: Vec<usize>,
        length: u16,
    }

    impl Filter {
        pub fn new() -> Self {
            let mut filter = Self {
                program: Vec::new(),
                own_pid: Vec::new(),
                length: 0,
            };
            filter.push(LOAD, SYSCALL_ARCH, 0, 0);
            filter.push(EQUALS, AUDIT_ARCH, 1, 0);
            filter.push(RETURN, libc::SECCOMP_RET_KILL_PROCESS, 0, 0);
            filter.push(LOAD, SYSCALL_NUMBER, 0, 0);
            for &(number, checks) in ALLOWED {
                filter.rule(number, checks);
            }
            filter.push(RETURN, libc::SECCOMP_RET_KILL_PROCESS, 0, 0);
            filter.length = u16::try_from(filter.program.len()).expect("the filter is short");
            filter
        }

        fn push(&mut self, code: u16, k: u32, jt: u8, jf: u8) {
            self.program.push(libc::sock_filter { code, jt, jf, k });
        }

        /// `number` passes when every check passes; the rule ends in allow, then
        /// kill, so the accumulator never needs the syscall number again.
        fn rule(&mut self, number: libc::c_long, checks: &[Check]) {
            let length = checks.iter().map(|check| check.length()).sum::<usize>() + 2;
            let skip = u8::try_from(length).expect("a rule is short");
            self.push(EQUALS, number as u32, 0, skip);
            let kill = self.program.len() + length - 1;
            let to_kill = |at: usize| u8::try_from(kill - at - 1).expect("a rule is short");
            for &check in checks {
                match check {
                    Check::OneOf(index, values) => {
                        self.push(LOAD, argument(index), 0, 0);
                        for (position, &value) in values.iter().enumerate() {
                            // A match skips the remaining values and the jump to kill.
                            let past = u8::try_from(values.len() - position).expect("few values");
                            self.push(EQUALS, value, past, 0);
                        }
                        let at = self.program.len();
                        self.push(JUMP, (kill - at - 1) as u32, 0, 0);
                    }
                    Check::OwnPid(index) => {
                        self.push(LOAD, argument(index), 0, 0);
                        let at = self.program.len();
                        self.own_pid.push(at);
                        self.push(EQUALS, 0, 0, to_kill(at));
                    }
                    Check::Without(index, bits) => {
                        self.push(LOAD, argument(index), 0, 0);
                        let at = self.program.len();
                        self.push(HAS_BITS, bits, to_kill(at), 0);
                    }
                    Check::With(index, bits) => {
                        self.push(LOAD, argument(index), 0, 0);
                        let at = self.program.len();
                        self.push(HAS_BITS, bits, 0, to_kill(at));
                    }
                }
            }
            self.push(RETURN, libc::SECCOMP_RET_ALLOW, 0, 0);
            self.push(RETURN, libc::SECCOMP_RET_KILL_PROCESS, 0, 0);
        }

        /// Confines every thread of this process (`SECCOMP_FILTER_FLAG_TSYNC`),
        /// with its own pid as the only process `tgkill` may signal. Needs
        /// `PR_SET_NO_NEW_PRIVS` first. Allocates nothing, so a child forked from
        /// a multithreaded process may call it.
        pub fn install(&mut self) -> io::Result<()> {
            let pid = rustix::process::getpid().as_raw_nonzero().get() as u32;
            for &at in &self.own_pid {
                self.program[at].k = pid;
            }
            let program = libc::sock_fprog {
                len: self.length,
                filter: self.program.as_mut_ptr(),
            };
            // SAFETY: `program` points at `length` initialized instructions that
            // outlive the call; the kernel copies them.
            let result = unsafe {
                libc::syscall(
                    libc::SYS_seccomp,
                    libc::SECCOMP_SET_MODE_FILTER,
                    libc::SECCOMP_FILTER_FLAG_TSYNC,
                    &program as *const libc::sock_fprog,
                )
            };
            match result {
                0 => Ok(()),
                // TSYNC names a thread it could not confine.
                1.. => Err(io::Error::from_raw_os_error(libc::EBUSY)),
                _ => Err(io::Error::last_os_error()),
            }
        }
    }

    impl Default for Filter {
        fn default() -> Self {
            Self::new()
        }
    }

    /// The wall-clock time a helper gets for one page, from its start.
    pub const DEADLINE: Duration = Duration::from_secs(10);
    /// The longest the client goes without running the caller's check.
    const TICK: Duration = Duration::from_millis(25);
    /// Helpers running at once across the app: requests come from each window's
    /// reader and the shared page lane.
    pub static HELPERS: Slots = Slots::new(2);

    /// Why a page request returned no page. Its wording is fixed: nothing the
    /// helper sends reaches it, only a count the client has validated.
    #[derive(Debug)]
    pub enum Failure {
        /// The caller's check failed; a helper that had started was killed and
        /// reaped first.
        Cancelled(anyhow::Error),
        /// The input exceeds a bound; no helper started.
        Refused(anyhow::Error),
        /// The helper reported a document error for zero-based `page`.
        Document { kind: ErrorKind, page: usize },
        /// The helper ran past the deadline, its CPU limit or its own alarm.
        TimedOut,
        /// The helper died on `signal`, stopped in the renderer or exited without
        /// a valid reply. The signal is for tests and diagnostics, never wording.
        Stopped { signal: Option<i32> },
        /// The reply was malformed, out of bounds, short, larger than the cap or
        /// followed by more bytes.
        Unreadable,
        /// The helper could not be started or could not confine itself.
        CouldNotStart,
    }

    impl fmt::Display for Failure {
        fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            let sentence = match self {
                Self::Cancelled(error) | Self::Refused(error) => {
                    return write!(formatter, "{error}");
                }
                Self::Document {
                    kind: ErrorKind::PageOutOfRange { page_count },
                    page,
                } => {
                    let pages = if *page_count == 1 { "page" } else { "pages" };
                    return write!(
                        formatter,
                        "PDF page {} is outside this document's {page_count} {pages}",
                        page + 1
                    );
                }
                // The other platforms' wording for the same document errors.
                Self::Document { kind, .. } => match kind {
                    ErrorKind::InputTooLarge => "PDF exceeds the 32 MiB input limit",
                    ErrorKind::NotPdf => "Unrecognized PDF header",
                    ErrorKind::PageBound => "PDF page exceeds the 100,000-page navigation bound",
                    ErrorKind::Corrupt => "Cannot read PDF; corrupt or unsupported document",
                    ErrorKind::Locked => {
                        "PDF is password protected; use explicit external inspection to unlock it"
                    }
                    ErrorKind::NoPages => "PDF contains no pages",
                    ErrorKind::TooManyPages => {
                        "PDF page count exceeds the 100,000-page navigation bound"
                    }
                    ErrorKind::InvalidPageSize => "Invalid PDF page dimensions",
                    ErrorKind::PageEdgeLimit => {
                        "Image dimensions exceed the 32768-pixel edge limit"
                    }
                    ErrorKind::PagePixelLimit => "Image exceeds the 32-million-pixel limit",
                    ErrorKind::Request | ErrorKind::PageOutOfRange { .. } => {
                        "The PDF renderer returned an unreadable result."
                    }
                    ErrorKind::RendererFailed => "The PDF renderer stopped on this page.",
                },
                Self::TimedOut => "The PDF page took longer than 10 seconds and was stopped.",
                Self::Stopped { .. } => "The PDF renderer stopped on this page.",
                Self::Unreadable => "The PDF renderer returned an unreadable result.",
                Self::CouldNotStart => "The PDF renderer could not start.",
            };
            formatter.write_str(sentence)
        }
    }

    impl std::error::Error for Failure {}

    /// A limit on helpers running at once. A waiting request keeps running its
    /// check, so cancelling it never waits for a slot.
    pub struct Slots {
        running: Mutex<usize>,
        freed: Condvar,
        limit: usize,
        draining: AtomicBool,
        /// `Slots::waiting`.
        #[cfg(any(test, feature = "test-support"))]
        waiting: AtomicUsize,
    }

    impl Slots {
        pub const fn new(limit: usize) -> Self {
            Self {
                running: Mutex::new(0),
                freed: Condvar::new(),
                limit,
                draining: AtomicBool::new(false),
                #[cfg(any(test, feature = "test-support"))]
                waiting: AtomicUsize::new(0),
            }
        }

        pub(crate) fn set_draining(&self, draining: bool) {
            let _guard = self.running.lock().unwrap_or_else(PoisonError::into_inner);
            self.draining.store(draining, Ordering::Release);
            self.freed.notify_all();
        }

        pub(crate) fn is_draining(&self) -> bool {
            self.draining.load(Ordering::Acquire)
        }

        pub(crate) fn wait_all_stopped(&self, timeout: Duration) -> bool {
            let deadline = Instant::now() + timeout;
            let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
            loop {
                if *running == 0 {
                    return true;
                }
                let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                    return false;
                };
                if remaining.is_zero() {
                    return false;
                }
                let (guard, result) = self
                    .freed
                    .wait_timeout(running, remaining)
                    .unwrap_or_else(PoisonError::into_inner);
                running = guard;
                if result.timed_out() && *running > 0 {
                    return false;
                }
            }
        }

        fn acquire(&self, check: &dyn Fn() -> anyhow::Result<()>) -> anyhow::Result<Slot<'_>> {
            #[cfg(any(test, feature = "test-support"))]
            let mut waiting = None;
            loop {
                if self.is_draining() {
                    return Err(anyhow::anyhow!(
                        "Finishing active work before restarting to update…"
                    ));
                }
                check()?;
                let running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
                let (mut running, _) = self
                    .freed
                    .wait_timeout_while(running, TICK, |running| {
                        *running >= self.limit && !self.is_draining()
                    })
                    .unwrap_or_else(PoisonError::into_inner);
                if self.is_draining() {
                    return Err(anyhow::anyhow!(
                        "Finishing active work before restarting to update…"
                    ));
                }
                if *running < self.limit {
                    *running += 1;
                    return Ok(Slot(self));
                }
                #[cfg(any(test, feature = "test-support"))]
                waiting.get_or_insert_with(|| Waiting::count(&self.waiting));
            }
        }

        /// Requests that found every slot taken for a whole tick and have since
        /// neither taken a slot nor been cancelled, so tests observe a waiting
        /// request rather than sleep while it waits.
        #[cfg(any(test, feature = "test-support"))]
        pub fn waiting(&self) -> usize {
            self.waiting.load(Ordering::SeqCst)
        }
    }

    /// One request counted in [`Slots::waiting`] until it leaves `acquire`.
    #[cfg(any(test, feature = "test-support"))]
    struct Waiting<'a>(&'a AtomicUsize);

    #[cfg(any(test, feature = "test-support"))]
    impl<'a> Waiting<'a> {
        fn count(waiting: &'a AtomicUsize) -> Self {
            waiting.fetch_add(1, Ordering::SeqCst);
            Self(waiting)
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    impl Drop for Waiting<'_> {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }

    struct Slot<'a>(&'a Slots);

    impl Drop for Slot<'_> {
        fn drop(&mut self) {
            *self
                .0
                .running
                .lock()
                .unwrap_or_else(PoisonError::into_inner) -= 1;
            self.0.freed.notify_all();
        }
    }

    /// Toggle process-wide update drain mode across all confined helpers
    /// (`pdf_helper`, `image_helper`, and `mesh_helper` share [`HELPERS`]).
    pub fn set_helpers_draining(draining: bool) {
        HELPERS.set_draining(draining);
    }

    /// Wait until all active confined helper child processes have been killed and
    /// reaped (within `timeout`). Does not re-latch draining on its own, so a
    /// concurrent `UpdateShutdownGate::reopen()` cannot be overwritten and leave
    /// helpers stuck in draining mode.
    pub fn stop_all_helpers_within(timeout: Duration) -> bool {
        if !HELPERS.is_draining() {
            return false;
        }
        HELPERS.freed.notify_all();
        HELPERS.wait_all_stopped(timeout)
    }

    /// The program and arguments that start a helper.
    pub struct HelperCommand {
        program: OsString,
        arguments: Vec<OsString>,
    }

    impl HelperCommand {
        /// This running executable as the helper of this process, even after a
        /// package upgrade replaced its file.
        pub fn current() -> Self {
            Self {
                program: "/proc/self/exe".into(),
                arguments: vec![
                    HELPER_FLAG.into(),
                    PROTOCOL_VERSION.to_string().into(),
                    std::process::id().to_string().into(),
                ],
            }
        }

        /// Any program as the helper: the real binary or a shell fake.
        #[cfg(any(test, feature = "test-support"))]
        pub fn new<A: Into<OsString>>(
            program: impl Into<OsString>,
            arguments: impl IntoIterator<Item = A>,
        ) -> Self {
            Self {
                program: program.into(),
                arguments: arguments.into_iter().map(Into::into).collect(),
            }
        }

        /// The program, then its arguments.
        #[cfg(any(test, feature = "test-support"))]
        pub fn argv(&self) -> Vec<&OsStr> {
            std::iter::once(self.program.as_os_str())
                .chain(self.arguments.iter().map(OsString::as_os_str))
                .collect()
        }

        fn spawn_with_stdin(&self, stdin: Stdio) -> io::Result<Child> {
            // No `pre_exec`, uid, gid or groups, so std keeps `posix_spawn` in the
            // multithreaded app.
            Command::new(&self.program)
                .args(&self.arguments)
                .env_clear()
                .current_dir("/")
                .stdin(stdin)
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
        }
    }

    /// Builds a sealed, read-only anonymous `memfd` holding `request` so the
    /// helper can read/mmap up to 32 MiB without 64 KiB pipe copies. Returns
    /// `Ok(None)` on `ENOSYS` or any OS failure so callers fall back to pipes.
    fn create_sealed_memfd(
        request: [&[u8]; 2],
        check: &dyn Fn() -> anyhow::Result<()>,
    ) -> anyhow::Result<Option<OwnedFd>> {
        let total = request[0].len().saturating_add(request[1].len());
        if total == 0 || total > MAX_REQUEST_BYTES {
            return Ok(None);
        }
        // MFD_NOEXEC_SEAL (Linux 6.3+) avoids kernel dmesg warnings when
        // vm.memfd_noexec=1; fall back to MFD_CLOEXEC | MFD_ALLOW_SEALING on older kernels.
        let base_flags = MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING;
        let fd = match rustix::fs::memfd_create(
            c"gitturtle-helper",
            base_flags | MemfdFlags::NOEXEC_SEAL,
        ) {
            Ok(fd) => fd,
            Err(rustix::io::Errno::INVAL) => {
                let Ok(fd) = rustix::fs::memfd_create(c"gitturtle-helper", base_flags) else {
                    return Ok(None);
                };
                fd
            }
            Err(_) => return Ok(None),
        };
        for slice in request {
            let mut offset = 0;
            while offset < slice.len() {
                check()?;
                let end = (offset + 2 * 1024 * 1024).min(slice.len());
                match rustix::io::write(&fd, &slice[offset..end]) {
                    Ok(0) => return Ok(None),
                    Ok(n) => offset += n,
                    Err(rustix::io::Errno::INTR) => {}
                    Err(_) => return Ok(None),
                }
            }
        }
        if rustix::fs::seek(&fd, SeekFrom::Start(0)) != Ok(0) {
            return Ok(None);
        }
        if rustix::fs::fcntl_add_seals(&fd, REQUIRED_MEMFD_SEALS).is_err() {
            return Ok(None);
        }
        Ok(Some(fd))
    }

    /// Runs one request in a new confined helper, for every frame: the helper
    /// program, its deadline and the slots it shares. [`Client`] renders PDF
    /// pages through it and `crate::image_helper::Client` decodes images.
    pub struct Runner<'a> {
        command: HelperCommand,
        deadline: Duration,
        slots: &'a Slots,
    }

    impl Runner<'static> {
        /// This executable as the helper, with the 10 s deadline and the app's
        /// two helper slots.
        pub fn new() -> Self {
            Self {
                command: HelperCommand::current(),
                deadline: DEADLINE,
                slots: &HELPERS,
            }
        }
    }

    impl Default for Runner<'static> {
        fn default() -> Self {
            Self::new()
        }
    }

    impl<'a> Runner<'a> {
        /// The helper command, deadline and slots a runner uses.
        #[cfg(any(test, feature = "test-support"))]
        pub fn parts(&self) -> (&HelperCommand, Duration, &'a Slots) {
            (&self.command, self.deadline, self.slots)
        }

        /// A runner for tests: another helper, a shorter deadline, own slots.
        #[cfg(any(test, feature = "test-support"))]
        pub fn with(command: HelperCommand, deadline: Duration, slots: &'a Slots) -> Self {
            Self {
                command,
                deadline,
                slots,
            }
        }

        /// Writes `request` to a new helper and collects at most `cap` reply
        /// bytes until it exits. Blocks the calling thread, which starts, feeds,
        /// waits for, kills and reaps the helper: the parent-death signal follows
        /// the thread that spawned it. `check` runs at least every 25 ms, also
        /// while waiting for a slot; the deadline counts from the helper's start.
        pub fn run(
            &self,
            request: [&[u8]; 2],
            cap: usize,
            check: &dyn Fn() -> anyhow::Result<()>,
        ) -> Outcome {
            self.run_timed(request, cap, check).0
        }

        /// [`Self::run`], and how long its helper held the slot: from the
        /// helper's start until it ended and was reaped, or zero when none
        /// started, so the wait for a slot never counts. A Markdown document
        /// totals its images' times (`crate::image_helper::DocumentImages`).
        pub fn run_timed(
            &self,
            request: [&[u8]; 2],
            cap: usize,
            check: &dyn Fn() -> anyhow::Result<()>,
        ) -> (Outcome, Duration) {
            let combined_check = || {
                if self.slots.is_draining() {
                    return Err(anyhow::anyhow!(
                        "Finishing active work before restarting to update…"
                    ));
                }
                check()
            };
            let _slot = match self.slots.acquire(&combined_check) {
                Ok(slot) => slot,
                Err(error) => return (Outcome::Cancelled(error), Duration::ZERO),
            };
            if let Err(error) = combined_check() {
                return (Outcome::Cancelled(error), Duration::ZERO);
            }
            let memfd = match create_sealed_memfd(request, &combined_check) {
                Ok(fd) => fd,
                Err(error) => return (Outcome::Cancelled(error), Duration::ZERO),
            };
            if let Err(error) = combined_check() {
                return (Outcome::Cancelled(error), Duration::ZERO);
            }
            let piped_stdin = memfd.is_none();
            let stdin = match memfd {
                Some(fd) => Stdio::from(fd),
                None => Stdio::piped(),
            };
            let Ok(child) = self.command.spawn_with_stdin(stdin) else {
                return (Outcome::CouldNotStart, Duration::ZERO);
            };
            let started = Instant::now();
            let Some(mut running) = Running::new(child, piped_stdin) else {
                return (Outcome::CouldNotStart, started.elapsed());
            };
            let (ending, reply) =
                running.exchange(request, cap, started + self.deadline, &combined_check);
            (Outcome::of(ending, reply), started.elapsed())
        }

        /// The wall-clock time one helper gets, from its start.
        pub fn deadline(&self) -> Duration {
            self.deadline
        }
    }

    /// How a helper run ended, the same for every frame: a reply counts only
    /// after exit status 0, and the frame's own reader decides the rest.
    pub enum Outcome {
        /// The helper exited with status 0 after writing this, at most the cap.
        Replied(Vec<u8>),
        /// The caller's check failed; a helper that had started was killed and
        /// reaped first.
        Cancelled(anyhow::Error),
        /// The helper ran past the deadline, its CPU limit or its own alarm.
        TimedOut,
        /// The helper died on `signal`, or exited with a code other than 0 and
        /// the setup codes, or could not be waited for.
        Stopped { signal: Option<i32> },
        /// The reply grew past the request's cap; the helper was killed.
        Oversized,
        /// The helper could not be started or could not confine itself.
        CouldNotStart,
    }

    impl Outcome {
        /// Signals and exit codes as section 6 maps them.
        fn of(ending: Ending, reply: Vec<u8>) -> Self {
            let status = match ending {
                Ending::Killed(Kill::Deadline) => return Self::TimedOut,
                Ending::Killed(Kill::Cancelled(error)) => return Self::Cancelled(error),
                Ending::Killed(Kill::Oversized) => return Self::Oversized,
                Ending::Killed(Kill::Unwaitable) => return Self::Stopped { signal: None },
                Ending::Exited(status) => status,
            };
            if let Some(signal) = status.signal() {
                return match signal {
                    libc::SIGXCPU | libc::SIGALRM => Self::TimedOut,
                    _ => Self::Stopped {
                        signal: Some(signal),
                    },
                };
            }
            match status.code() {
                Some(0) => Self::Replied(reply),
                Some(code) if (exit::ARGUMENTS..=exit::CONFINEMENT).contains(&code) => {
                    Self::CouldNotStart
                }
                _ => Self::Stopped { signal: None },
            }
        }

        /// The outcome of a helper that ended with `status` after writing
        /// `reply`, so tests can cover the signals that would make a fake helper
        /// dump core.
        #[cfg(any(test, feature = "test-support"))]
        pub fn exited(status: ExitStatus, reply: &[u8]) -> Self {
            Self::of(Ending::Exited(status), reply.to_vec())
        }
    }

    /// Renders PDF pages in confined helper processes, one per request.
    pub struct Client<'a> {
        runner: Runner<'a>,
    }

    impl Client<'static> {
        /// This executable as the helper, with the 10 s deadline and the app's
        /// two helper slots.
        pub fn new() -> Self {
            Self {
                runner: Runner::new(),
            }
        }
    }

    impl Default for Client<'static> {
        fn default() -> Self {
            Self::new()
        }
    }

    impl<'a> Client<'a> {
        /// The helper command, deadline and slots a client uses.
        #[cfg(any(test, feature = "test-support"))]
        pub fn parts(&self) -> (&HelperCommand, Duration, &'a Slots) {
            self.runner.parts()
        }

        /// A client for tests: another helper, a shorter deadline, own slots.
        #[cfg(any(test, feature = "test-support"))]
        pub fn with(command: HelperCommand, deadline: Duration, slots: &'a Slots) -> Self {
            Self {
                runner: Runner::with(command, deadline, slots),
            }
        }

        /// Zero-based `page` of `pdf` and its text, from a new helper through
        /// [`Runner::run`], with the page frame's cap.
        pub fn render(
            &self,
            pdf: &[u8],
            page: usize,
            check: &dyn Fn() -> anyhow::Result<()>,
        ) -> Result<PageReply, Failure> {
            let header = encode_request(page, pdf).map_err(Failure::Refused)?;
            classify(
                self.runner.run([&header, pdf], MAX_REPLY_BYTES, check),
                page,
            )
        }

        /// Bounded case-insensitive text search across `pdf` inside a fresh
        /// confined helper process (`GTPS`/`GTPR` frame).
        pub fn search_text(
            &self,
            pdf: &[u8],
            query: &str,
            check: &dyn Fn() -> anyhow::Result<()>,
        ) -> Result<gitturtle_preview::PdfSearchReply, Failure> {
            let prefix = encode_search_request(query, pdf).map_err(Failure::Refused)?;
            classify_search(
                self.runner
                    .run([&prefix, pdf], MAX_SEARCH_REPLY_BYTES, check),
            )
        }
    }

    /// How the exchange with a helper ended.
    enum Ending {
        Exited(ExitStatus),
        /// The client killed and reaped the helper.
        Killed(Kill),
    }

    enum Kill {
        Deadline,
        Cancelled(anyhow::Error),
        Oversized,
        /// Waiting for the helper failed.
        Unwaitable,
    }

    /// A started helper. Dropping it kills and reaps the process on every path;
    /// `Child::kill` does nothing once a wait has succeeded, so a reused pid is
    /// never signalled.
    struct Running {
        child: Child,
        input: Option<ChildStdin>,
        output: Option<ChildStdout>,
        /// Readable once the helper exits, where the kernel has pidfds (5.3).
        exited: Option<OwnedFd>,
    }

    impl Running {
        /// `None` when its pipes cannot be set up; dropping it reaps the child.
        fn new(mut child: Child, piped_stdin: bool) -> Option<Self> {
            let running = Self {
                input: if piped_stdin {
                    child.stdin.take()
                } else {
                    None
                },
                output: child.stdout.take(),
                exited: pidfd(child.id()),
                child,
            };
            if let Some(input) = running.input.as_ref() {
                non_blocking(input.as_fd()).ok()?;
            }
            non_blocking(running.output.as_ref()?.as_fd()).ok()?;
            Some(running)
        }

        /// Writes `request` and collects the whole reply, at most `cap` bytes,
        /// until the helper exits, the deadline passes or `check` fails.
        fn exchange(
            &mut self,
            request: [&[u8]; 2],
            cap: usize,
            deadline: Instant,
            check: &dyn Fn() -> anyhow::Result<()>,
        ) -> (Ending, Vec<u8>) {
            let mut reply = Vec::new();
            let mut written = 0;
            let mut reading = true;
            let mut chunk = vec![0; 64 * 1024];
            // Without a pidfd, waiting for the exit backs off from 1 ms to a tick.
            let mut backoff = Duration::from_millis(1);
            loop {
                if let Err(error) = check() {
                    return (self.kill(Kill::Cancelled(error)), reply);
                }
                let now = Instant::now();
                if now >= deadline {
                    return (self.kill(Kill::Deadline), reply);
                }
                let mut wait = (deadline - now).min(TICK);
                if !reading {
                    // The reply is complete once the helper closes its output.
                    match self.child.try_wait() {
                        Ok(Some(status)) => return (Ending::Exited(status), reply),
                        Ok(None) if self.exited.is_none() => {
                            wait = wait.min(backoff);
                            backoff = (backoff * 2).min(TICK);
                        }
                        Ok(None) => {}
                        Err(_) => return (self.kill(Kill::Unwaitable), reply),
                    }
                }
                let (input_ready, output_ready) = {
                    let mut polled = Vec::with_capacity(3);
                    let output_idx = if reading {
                        self.output.as_ref().map(|fd| {
                            let idx = polled.len();
                            polled.push(PollFd::new(fd, PollFlags::IN));
                            idx
                        })
                    } else {
                        None
                    };
                    let input_idx = self.input.as_ref().map(|fd| {
                        let idx = polled.len();
                        polled.push(PollFd::new(fd, PollFlags::OUT));
                        idx
                    });
                    if !reading && let Some(fd) = self.exited.as_ref() {
                        polled.push(PollFd::new(fd, PollFlags::IN));
                    }
                    let timeout = Timespec::try_from(wait.max(Duration::from_millis(1))).ok();
                    if rustix::event::poll(&mut polled, timeout.as_ref()).is_err() {
                        continue;
                    }
                    (
                        input_idx.is_some_and(|idx| !polled[idx].revents().is_empty()),
                        output_idx.is_some_and(|idx| !polled[idx].revents().is_empty()),
                    )
                };
                if input_ready {
                    self.write(request, &mut written);
                }
                if output_ready && !self.read(&mut reply, cap, &mut chunk, &mut reading) {
                    return (self.kill(Kill::Oversized), reply);
                }
            }
        }

        /// Writes what the pipe takes; stops writing once everything is written
        /// or the helper closed its input.
        fn write(&mut self, request: [&[u8]; 2], written: &mut usize) {
            let Some(input) = self.input.as_mut() else {
                return;
            };
            let [header, body] = request;
            loop {
                let rest = match header.get(*written..) {
                    Some(rest) if !rest.is_empty() => rest,
                    _ => &body[*written - header.len()..],
                };
                if rest.is_empty() {
                    self.input = None;
                    return;
                }
                match input.write(rest) {
                    Ok(count) => *written += count,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => return,
                    Err(_) => {
                        self.input = None;
                        return;
                    }
                }
            }
        }

        /// Reads what the pipe holds into `reply`; false once it exceeds `cap`.
        fn read(
            &mut self,
            reply: &mut Vec<u8>,
            cap: usize,
            chunk: &mut [u8],
            reading: &mut bool,
        ) -> bool {
            let Some(output) = self.output.as_mut() else {
                *reading = false;
                return true;
            };
            loop {
                match output.read(chunk) {
                    Ok(0) => {
                        *reading = false;
                        self.input = None;
                        return true;
                    }
                    Ok(count) => {
                        if reply.len() + count > cap {
                            return false;
                        }
                        reply.extend_from_slice(&chunk[..count]);
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => return true,
                    Err(_) => {
                        *reading = false;
                        return true;
                    }
                }
            }
        }

        fn kill(&mut self, why: Kill) -> Ending {
            let _ = self.child.kill();
            let _ = self.child.wait();
            Ending::Killed(why)
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    /// A pidfd for `pid`, a child not yet waited for, so the pid is still ours.
    fn pidfd(pid: u32) -> Option<OwnedFd> {
        let pid = Pid::from_raw(i32::try_from(pid).ok()?)?;
        rustix::process::pidfd_open(pid, PidfdFlags::empty()).ok()
    }

    fn non_blocking(fd: BorrowedFd<'_>) -> io::Result<()> {
        let flags = rustix::fs::fcntl_getfl(fd).map_err(io::Error::from)?;
        rustix::fs::fcntl_setfl(fd, flags | OFlags::NONBLOCK).map_err(io::Error::from)
    }

    /// [`classify`] for a helper that ended with `status`, so tests can cover the
    /// signals that would make a fake helper dump core.
    #[cfg(any(test, feature = "test-support"))]
    pub fn classify_exit(
        status: ExitStatus,
        reply: &[u8],
        page: usize,
    ) -> Result<PageReply, Failure> {
        classify(Outcome::exited(status, reply), page)
    }

    /// Success needs a valid frame for the requested page and exit status 0.
    fn classify(outcome: Outcome, page: usize) -> Result<PageReply, Failure> {
        let reply = match outcome {
            Outcome::Replied(reply) => reply,
            Outcome::Cancelled(error) => return Err(Failure::Cancelled(error)),
            Outcome::TimedOut => return Err(Failure::TimedOut),
            Outcome::Stopped { signal } => return Err(Failure::Stopped { signal }),
            Outcome::Oversized => return Err(Failure::Unreadable),
            Outcome::CouldNotStart => return Err(Failure::CouldNotStart),
        };
        match read_reply(&reply[..]) {
            Ok(Ok(rendered)) if rendered.page == page => Ok(rendered),
            // A count the request contradicts is a malformed reply.
            Ok(Err(ErrorKind::PageOutOfRange { page_count })) if page_count > page => {
                Err(Failure::Unreadable)
            }
            Ok(Err(kind)) => Err(Failure::Document { kind, page }),
            Ok(Ok(_)) | Err(_) => Err(Failure::Unreadable),
        }
    }

    fn classify_search(outcome: Outcome) -> Result<gitturtle_preview::PdfSearchReply, Failure> {
        let reply = match outcome {
            Outcome::Replied(reply) => reply,
            Outcome::Cancelled(error) => return Err(Failure::Cancelled(error)),
            Outcome::TimedOut => return Err(Failure::TimedOut),
            Outcome::Stopped { signal } => return Err(Failure::Stopped { signal }),
            Outcome::Oversized => return Err(Failure::Unreadable),
            Outcome::CouldNotStart => return Err(Failure::CouldNotStart),
        };
        match read_search_reply(&reply[..]) {
            Ok(Ok(found)) => Ok(found),
            Ok(Err(kind)) => Err(Failure::Document { kind, page: 0 }),
            Err(_) => Err(Failure::Unreadable),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::should_fallback_from_close_range;

        #[test]
        fn close_range_falls_back_on_enosys_and_eperm_only() {
            assert!(should_fallback_from_close_range(Some(libc::ENOSYS)));
            assert!(should_fallback_from_close_range(Some(libc::EPERM)));
            assert!(!should_fallback_from_close_range(Some(libc::EINVAL)));
            assert!(!should_fallback_from_close_range(Some(libc::EBADF)));
            assert!(!should_fallback_from_close_range(None));
        }
    }
}

#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
pub use linux::*;

#[cfg(not(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
)))]
/// No-op on targets without the Linux confined helper.
pub fn run_if_requested() {}

#[cfg(not(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
)))]
/// No-op on targets without the Linux confined helper.
pub fn set_helpers_draining(_draining: bool) {}

#[cfg(not(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
)))]
/// No-op on targets without the Linux confined helper.
pub fn stop_all_helpers_within(_timeout: std::time::Duration) -> bool {
    true
}
