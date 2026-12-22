//! Talking with a program for as long as it lasts: ssh.

use std::ffi::OsString;
use std::io;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use base::{Error, Kind};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use rustix::process::Signal;

use crate::group::{Group, Pipe, error};

/// How much of its standard error is kept: the end.
const SAID_MAX: usize = 4096;
/// Reads at the end for what is still in that pipe, which holds 64 KiB.
const LAST_READS: u32 = 16;
/// How often to look whether it has ended.
const LOOK_EVERY: Duration = Duration::from_millis(10);

/// How it ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct End {
    /// `None` if a signal ended it.
    pub status: Option<i32>,
    /// The end of what it wrote to standard error.
    pub said: Vec<u8>,
}

/// A running program, its standard input and output in our hands. Dropped: it is killed, with
/// everything it started.
#[derive(Debug)]
pub struct Talk {
    group: Group,
    /// `None` once it was told that no more comes.
    to: Option<OwnedFd>,
    from: Pipe,
    said: Pipe,
}

impl Talk {
    /// Starts `command`, a program and its arguments.
    ///
    /// # Errors
    /// What keeps it from starting.
    pub fn start(command: &[OsString]) -> Result<Self, Error> {
        let Some((program, arguments)) = command.split_first() else {
            return Err(Error::new(Kind::InvalidArgument, "No program to run"));
        };
        let mut command = Command::new(program);
        command.args(arguments);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut group = Group::start(&mut command)?;
        let (to, from, said) = (group.input()?, group.out()?, group.said()?);
        Ok(Self { group, to, from, said })
    }

    /// Waits until it says something, one of `others` is readable, or, if `wants_to_write`, it takes
    /// something; for `time` at most. What it said is then in [`Self::input`]: `true` if that is more.
    ///
    /// # Errors
    /// When the system can't wait.
    pub fn wait(
        &mut self,
        others: &[BorrowedFd<'_>],
        wants_to_write: bool,
        time: Duration,
    ) -> Result<bool, Error> {
        let to = self.to.as_ref().filter(|_| wants_to_write);
        let pipes = [self.from.fd(), self.said.fd()];
        let readable = pipes.into_iter().flatten().map(|fd| PollFd::new(fd, PollFlags::IN));
        let mut fds: Vec<_> = readable.collect();
        fds.extend(others.iter().map(|fd| PollFd::from_borrowed_fd(*fd, PollFlags::IN)));
        fds.extend(to.map(|fd| PollFd::new(fd, PollFlags::OUT)));
        match poll(&mut fds, Timespec::try_from(time).ok().as_ref()) {
            Ok(_) | Err(Errno::INTR) => {}
            Err(errno) => return Err(error(errno)),
        }
        // Neither pipe makes us wait: reading one with nothing in it says so.
        self.said.read_tail(SAID_MAX);
        Ok(self.from.read())
    }

    /// What it said, for the caller to take out.
    pub const fn input(&mut self) -> &mut Vec<u8> {
        &mut self.from.got
    }

    /// `false`: it will say nothing more.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.from.is_open()
    }

    /// Writes as much of `bytes` as it takes now, and says how much that is.
    ///
    /// # Errors
    /// When it doesn't listen any more.
    pub fn write(&self, bytes: &[u8]) -> io::Result<usize> {
        let Some(to) = &self.to else { return Err(io::ErrorKind::BrokenPipe.into()) };
        match rustix::io::write(to, bytes) {
            Err(Errno::AGAIN | Errno::INTR) => Ok(0),
            written => Ok(written?),
        }
    }

    /// Tells it that nothing more comes.
    pub fn finish_writing(&mut self) {
        self.to = None;
    }

    /// The end of what it has written to standard error so far.
    #[must_use]
    pub fn said(&self) -> &[u8] {
        &self.said.got
    }

    /// Lets it end by itself for `patience`, and then ends it.
    #[must_use]
    pub fn end(mut self, patience: Duration) -> End {
        self.to = None;
        let started = Instant::now();
        while matches!(self.group.has_ended(), Ok(false)) && started.elapsed() < patience {
            self.said.read_tail(SAID_MAX);
            thread::sleep(LOOK_EVERY);
        }
        // Also what it may have left behind.
        self.group.signal(Signal::KILL);
        let status = self.group.take_end().ok().and_then(|status| status.code());
        for _ in 0..LAST_READS {
            if !self.said.read_tail(SAID_MAX) {
                break;
            }
        }
        End { status, said: self.said.got }
    }
}
