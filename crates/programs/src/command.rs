//! Running an action's command and waiting for it.

use std::ffi::OsString;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use base::{Error, Kind, to_shown};
use rustix::process::Signal;

use crate::group::{Group, shown};

/// How often to look whether it was cancelled.
const LOOK_EVERY: Duration = Duration::from_millis(100);
/// How long it has to end by itself once asked to.
const GRACE: Duration = Duration::from_secs(2);
/// How much of what it says is kept: the end.
const SAID_MAX: usize = 2048;
/// How many lines of that are shown when it fails.
const LINES_SHOWN: usize = 3;
/// Reads at the end for what is still in the pipe, which holds 64 KiB: something it left behind may
/// go on printing for ever.
const LAST_READS: u32 = 16;

fn how(status: ExitStatus) -> String {
    match status.signal() {
        Some(_) => status.to_string(),
        None => format!("exit status {}", status.code().unwrap_or_default()),
    }
}

fn last_lines(said: &[u8]) -> String {
    let text = to_shown(said.trim_ascii());
    let from = text.rmatch_indices('\n').nth(LINES_SHOWN.saturating_sub(1));
    let from = from.map_or(0, |(at, _)| at.saturating_add(1));
    text.get(from..).unwrap_or_default().to_owned()
}

/// Runs `command`, a program and its arguments, in `folder`, and waits for it. Nobody sees what it
/// prints, except when it fails: then the end of what it said is in the error. While it runs,
/// `is_cancelled` is asked: then it and everything it started get a moment to end, and are killed.
///
/// # Errors
/// What keeps it from starting, `Cancelled`, or `Failed` when its exit status isn't 0.
pub fn run(
    command: &[OsString],
    folder: &Path,
    is_cancelled: &mut dyn FnMut() -> bool,
) -> Result<(), Error> {
    let Some((program, arguments)) = command.split_first() else {
        return Err(Error::new(Kind::InvalidArgument, "No program to run"));
    };
    let mut command = Command::new(program);
    command.args(arguments).current_dir(folder);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    let mut group = Group::start(&mut command)?;
    let (nothing, mut said) = (group.out()?, group.said()?);
    let mut asked_at = None;
    while !group.has_ended()? {
        group.wait([&nothing, &said], None, LOOK_EVERY)?;
        said.read_tail(SAID_MAX);
        match asked_at {
            None if is_cancelled() => {
                group.signal(Signal::TERM);
                asked_at = Some(Instant::now());
            }
            Some(at) if Instant::now().saturating_duration_since(at) > GRACE => {
                group.signal(Signal::KILL);
            }
            None | Some(_) => {}
        }
    }
    if asked_at.is_some() {
        group.signal(Signal::KILL); // whatever it left behind
        return Err(Error::cancelled());
    }
    for _ in 0..LAST_READS {
        if !said.read_tail(SAID_MAX) {
            break;
        }
    }
    let status = group.take_end()?;
    if status.success() {
        return Ok(());
    }
    let lines = last_lines(&said.got);
    let colon = if lines.is_empty() { "" } else { ":\n" };
    let text = format!("{} failed ({}){colon}{lines}", shown(&command), how(status));
    Err(Error::new(Kind::Failed, text))
}
