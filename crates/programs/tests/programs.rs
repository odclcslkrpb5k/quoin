//! Programs run to their end, or stopped.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use base::{Error, Kind};
use programs::{Limits, Output, account, capture, group_name, launch, run, user_name};

/// Enough for all of them.
const LIMITS: Limits = Limits { time: Duration::from_secs(20), bytes: 1 << 20 };

fn shell(script: &str, limits: Limits) -> Result<Output, Error> {
    capture(Command::new("sh").args(["-c", script]), limits, None)
}

fn run_shell(script: &str, is_cancelled: &mut dyn FnMut() -> bool) -> Result<(), Error> {
    let command = ["sh", "-c", script].map(OsString::from);
    run(&command, Path::new("/tmp"), is_cancelled)
}

/// A file that a program leaves behind if it isn't stopped.
fn mark(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("quoin-mark-{name}-{}", std::process::id()))
}

#[test]
fn what_it_prints_is_kept_whatever_its_status() {
    let ran = shell("echo out; echo one >&2; echo 'two ' >&2; exit 3", LIMITS).unwrap();
    assert_eq!((ran.out.as_slice(), ran.status.code()), (b"out\n".as_slice(), Some(3)));
    assert_eq!(ran.last_line(), "two");
    let silent = shell("cat", LIMITS).unwrap();
    assert_eq!((silent.out.len(), silent.last_line().as_str()), (0, ""));
    // More than a pipe holds, on both at once.
    let much = shell("head -c 900000 /dev/zero; head -c 900000 /dev/zero >&2", LIMITS).unwrap();
    assert_eq!((much.out.len(), much.said.len()), (900_000, 2048));
}

#[test]
fn limits_end_it_and_all_it_started() {
    let mark = mark("limits");
    let script = format!("(sleep 1; touch {}) & sleep 60", mark.display());
    let short = Limits { time: Duration::from_millis(200), ..LIMITS };
    let late = shell(&script, short).unwrap_err();
    assert_eq!((late.kind, late.text.as_str()), (Kind::TimedOut, "sh took more than 0 s"));
    let endless = shell("yes", LIMITS).unwrap_err();
    assert_eq!((endless.kind, endless.text.as_str()), (Kind::NoSpace, "sh printed too much"));
    std::thread::sleep(Duration::from_millis(1200));
    assert!(!mark.exists());
}

#[test]
fn a_program_that_is_not_there_is_not_found() {
    let none = capture(&mut Command::new("no-such-program"), LIMITS, None).unwrap_err();
    assert_eq!(none.kind, Kind::NotFound);
    assert!(none.text.starts_with("Couldn't run no-such-program: "), "{}", none.text);
    let command = [OsString::from("no-such-program")];
    let none = run(&command, Path::new("/"), &mut || false).unwrap_err();
    assert_eq!(none.kind, Kind::NotFound);
    assert_eq!(run(&[], Path::new("/"), &mut || false).unwrap_err().kind, Kind::InvalidArgument);
}

#[test]
fn a_command_that_fails_says_why() {
    run_shell("test \"$(pwd)\" = /tmp; echo unseen", &mut || false).unwrap();
    let failed = run_shell("printf '1\\n2\\n3\\n4\\n' >&2; exit 7", &mut || false).unwrap_err();
    assert_eq!(
        (failed.kind, failed.text.as_str()),
        (Kind::Failed, "sh failed (exit status 7):\n2\n3\n4")
    );
    let silent = run_shell("exit 1", &mut || false).unwrap_err();
    assert_eq!(silent.text, "sh failed (exit status 1)");
    let killed = run_shell("kill -9 $$", &mut || false).unwrap_err();
    assert!(killed.text.contains("SIGKILL"), "{}", killed.text);
}

#[test]
fn a_command_does_not_wait_for_what_it_left_running() {
    let started = Instant::now();
    run_shell("sleep 30 &", &mut || false).unwrap();
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_cancelled_command_ends_even_if_it_will_not() {
    let mark = mark("cancelled");
    let mut is_cancelled = || true;
    let started = Instant::now();
    let script = format!("trap '' TERM; (sleep 4; touch {}) & sleep 60; sleep 60", mark.display());
    let ended = run_shell(&script, &mut is_cancelled).unwrap_err();
    assert_eq!(ended.kind, Kind::Cancelled);
    let took = started.elapsed();
    assert!(took >= Duration::from_secs(2) && took < Duration::from_secs(4), "{took:?}");
    std::thread::sleep(Duration::from_millis(2500));
    assert!(!mark.exists(), "nor what it started");
}

#[test]
fn users_and_groups_have_names() {
    assert_eq!(user_name(0).as_deref(), Some("root"));
    assert_eq!(group_name(0).as_deref(), Some("root"));
    let root = account(0).unwrap();
    assert_eq!((root.name.as_str(), root.home.as_path()), ("root", Path::new("/root")));
    assert!(root.shell.is_absolute());
    assert_eq!(user_name(3_999_999_999), None);
}

#[test]
fn a_launched_program_goes_on_by_itself() {
    let mark = mark("launched");
    let script = format!(
        "printf '%s %s %s' \"$PWD\" \"$GREETING\" \"$(cat)\" > {0}.new; mv {0}.new {0}; sleep 0.1",
        mark.display()
    );
    let command = ["sh", "-c", &script].map(OsString::from);
    let hello = [("GREETING", OsStr::new("hello"))];
    let id = launch(&command, Path::new("/tmp"), &hello).unwrap();
    let process = PathBuf::from(format!("/proc/{id}"));
    let about = std::fs::read_to_string(process.join("stat")).unwrap();
    let group = about.rsplit(") ").next().unwrap().split(' ').nth(2).unwrap().to_owned();
    assert_eq!(group, id.to_string(), "a group of its own");
    let end = Instant::now() + Duration::from_secs(10);
    // It ends by itself, and nothing of it stays.
    while process.exists() {
        assert!(Instant::now() < end, "it is still there");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(std::fs::read_to_string(&mark).unwrap(), "/tmp hello ", "nothing to read");
    std::fs::remove_file(&mark).unwrap();

    let none = launch(&[OsString::from("no-such-program")], Path::new("/"), &[]).unwrap_err();
    assert_eq!(none.kind, Kind::NotFound);
    assert!(none.text.starts_with("Couldn't start no-such-program: "), "{}", none.text);
    assert!(launch(&command, Path::new("/no/such/folder"), &[]).is_err());
    assert_eq!(launch(&[], Path::new("/"), &[]).unwrap_err().kind, Kind::InvalidArgument);
}
