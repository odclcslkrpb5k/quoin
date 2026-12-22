//! Running a program for what it prints.

use std::os::fd::AsFd;
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use base::{Error, Kind, to_shown};

use crate::group::{Group, shown};

/// How much of what it says on standard error is kept: the end.
const SAID_MAX: usize = 2048;

/// What a program may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub time: Duration,
    /// Of its standard output.
    pub bytes: usize,
}

/// What a program that ran to its end printed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    pub out: Vec<u8>,
    /// The end of what it said on standard error.
    pub said: Vec<u8>,
    pub status: ExitStatus,
}

impl Output {
    /// The last line it said on standard error, which mostly tells why it failed. Empty if it said
    /// nothing.
    #[must_use]
    pub fn last_line(&self) -> String {
        let said = self.said.trim_ascii();
        to_shown(said.rsplit(|&byte| byte == b'\n').next().unwrap_or_default())
    }
}

/// Runs `command` and keeps what it prints, whatever its exit status.
///
/// # Errors
/// `NotFound` when there is no such program, and what else keeps it from starting; `Cancelled` when
/// `stop` became readable; `TimedOut`; `NoSpace` when it printed more than allowed. It has been
/// killed then.
pub fn capture(
    command: &mut Command,
    limits: Limits,
    stop: Option<&dyn AsFd>,
) -> Result<Output, Error> {
    let end = Instant::now().checked_add(limits.time);
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut group = Group::start(command)?;
    let (mut out, mut said) = (group.out()?, group.said()?);
    // Whoever holds the pipes may still print, also after the program itself has ended.
    while out.is_open() || said.is_open() || !group.has_ended()? {
        let left = end.map_or(Duration::MAX, |end| end.saturating_duration_since(Instant::now()));
        if left.is_zero() {
            let text = format!("{} took more than {} s", shown(command), limits.time.as_secs());
            return Err(Error::new(Kind::TimedOut, text));
        }
        if group.wait([&out, &said], stop, left)? {
            return Err(Error::cancelled());
        }
        out.read();
        said.read_tail(SAID_MAX);
        if out.got.len() > limits.bytes {
            return Err(Error::new(Kind::NoSpace, format!("{} printed too much", shown(command))));
        }
    }
    let status = group.take_end()?;
    Ok(Output { out: out.got, said: said.got, status })
}
