//! What this process gives up before it reads a stranger's file. Adapted from Jackstay's thumbnail
//! helper (the same owner), which reads its standard input; this one reads a file it opened.

use std::collections::BTreeMap;
use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;

use rustix::process::{DumpableBehavior, Resource, Rlimit};
use seccompiler::{
    BackendError, SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter,
    SeccompRule, TargetArch,
};

/// The most memory it may have, in bytes: a decoded icon of the largest size accepted is 64 MiB,
/// and is held twice while its colours are prepared.
const MEMORY_MAX: u64 = 512 << 20;
/// The most processor time, in seconds. Quoin stops waiting at about the same time.
const CPU_SECONDS: u64 = 10;

/// The system calls allowed with any arguments: memory, a panic's, and exiting. Found by running
/// tests/programs/appimage.py; any other kills the process.
const ALLOWED: [i64; 14] = [
    libc::SYS_mmap,
    libc::SYS_munmap,
    libc::SYS_mremap,
    libc::SYS_mprotect,
    libc::SYS_brk,
    libc::SYS_madvise,
    libc::SYS_futex,
    libc::SYS_getrandom,
    // The message of a panic names the thread.
    libc::SYS_gettid,
    libc::SYS_sigaltstack,
    libc::SYS_rt_sigprocmask,
    libc::SYS_rt_sigreturn,
    libc::SYS_exit,
    libc::SYS_exit_group,
];

/// Memory and processor time; no new files, no other process, no core dump, no new privileges.
pub(crate) fn limit() -> io::Result<()> {
    let limits = [
        (Resource::As, MEMORY_MAX),
        (Resource::Cpu, CPU_SECONDS),
        (Resource::Core, 0),
        (Resource::Nproc, 0),
    ];
    for (resource, most) in limits {
        // A lower limit that is already there stays: raising one is refused.
        let most = rustix::process::getrlimit(resource).maximum.map_or(most, |hard| hard.min(most));
        rustix::process::setrlimit(resource, Rlimit { current: Some(most), maximum: Some(most) })?;
    }
    rustix::process::set_dumpable_behavior(DumpableBehavior::NotDumpable)?;
    rustix::thread::set_no_new_privs(true)?;
    Ok(())
}

/// From here on: read `file`, write to standard output and error, and what [`ALLOWED`] says.
pub(crate) fn lock(file: &File) -> io::Result<()> {
    let program = u64::try_from(file.as_raw_fd())
        .map_err(io::Error::other)
        .and_then(|fd| filter(fd).map_err(io::Error::other))?;
    seccompiler::apply_filter(&program).map_err(io::Error::other)
}

fn filter(file: u64) -> Result<seccompiler::BpfProgram, BackendError> {
    let only = |fd: u64| {
        SeccompCondition::new(0, SeccompCmpArgLen::Dword, SeccompCmpOp::Eq, fd)
            .and_then(|is_it| SeccompRule::new(vec![is_it]))
    };
    let mut rules: BTreeMap<i64, Vec<SeccompRule>> =
        ALLOWED.iter().map(|call| (*call, Vec::new())).collect();
    rules.insert(libc::SYS_pread64, vec![only(file)?]);
    rules.insert(libc::SYS_write, vec![only(1)?, only(2)?]);
    let arch = TargetArch::try_from(std::env::consts::ARCH)?;
    SeccompFilter::new(rules, SeccompAction::KillProcess, SeccompAction::Allow, arch)?.try_into()
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::os::unix::fs::FileExt;
    use std::os::unix::process::ExitStatusExt;
    use std::process::Command;

    use super::*;

    /// Tells [`tries_it`] what to try.
    const TRY: &str = "QUOIN_TEST_TRY";

    /// Not a test by itself: `anything_else_ends_it` runs it in a process of its own.
    #[test]
    #[ignore = "run by anything_else_ends_it, in a process that may be killed"]
    fn tries_it() -> io::Result<()> {
        let what = std::env::var(TRY).map_err(io::Error::other)?;
        let (file, mut other) = (File::open("/proc/self/exe")?, File::create("/dev/null")?);
        let mut byte = [0];
        lock(&file)?;
        match what.as_str() {
            "what it may" => {
                file.read_exact_at(&mut byte, 1)?;
                io::stderr().write_all(&byte)?;
                drop(vec![1_u8; 1 << 22]);
            }
            "panic" => {
                // resume_unwind alone would skip the message, which is written from here too.
                let caught = std::panic::catch_unwind(|| [0_u8; 1][std::hint::black_box(1)]);
                caught.err().ok_or_else(|| io::Error::other("no panic"))?;
            }
            "read another file" => drop(other.read_at(&mut byte, 0)),
            "write to another file" => drop(other.write(&byte)),
            "open a file" => drop(File::open("/dev/null")),
            "remove a file" => drop(std::fs::remove_file("/nonexistent")),
            "run a program" => drop(Command::new("/bin/true").status()),
            "connect" => drop(std::net::TcpStream::connect(("127.0.0.1", 9))),
            "start a thread" => drop(std::thread::Builder::new().spawn(|| ())),
            "signal a process" => {
                rustix::process::test_kill_process(rustix::process::Pid::INIT)?;
            }
            _ => return Err(io::Error::other("nothing to try")),
        }
        std::process::exit(0)
    }

    fn how_it_ends(what: &str) -> std::process::ExitStatus {
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "confine::tests::tries_it", "--ignored", "--nocapture"])
            .env(TRY, what)
            .status()
            .unwrap()
    }

    #[test]
    fn what_it_needs_is_allowed() {
        for what in ["what it may", "panic"] {
            assert_eq!(how_it_ends(what).code(), Some(0), "{what}");
        }
    }

    #[test]
    fn anything_else_ends_it() {
        for what in [
            "read another file",
            "write to another file",
            "open a file",
            "remove a file",
            "run a program",
            "connect",
            "start a thread",
            "signal a process",
        ] {
            assert_eq!(how_it_ends(what).signal(), Some(libc::SIGSYS), "{what}");
        }
    }
}
