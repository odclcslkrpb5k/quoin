//! A program that is running, and what it prints.

use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus};
use std::time::Duration;

use base::Error;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::OFlags;
use rustix::io::Errno;
use rustix::process::{Pid, PidfdFlags, Signal, WaitId, WaitIdOptions};

/// How much is read at a time: what a pipe holds.
const CHUNK: usize = 64 << 10;
/// Where the system can't wake us when a program ends (before Linux 5.3), how often to look.
const LOOK_EVERY: Duration = Duration::from_millis(50);

pub(crate) fn error(errno: Errno) -> Error {
    Error::from_errno(errno.raw_os_error())
}

/// What a program is called in a message.
pub(crate) fn shown(command: &Command) -> String {
    let program = Path::new(command.get_program());
    program.file_name().unwrap_or(program.as_os_str()).display().to_string()
}

/// A program in a process group of its own. Dropped before its end was taken: killed, with everything
/// it started.
#[derive(Debug)]
pub(crate) struct Group {
    child: Child,
    pid: Pid,
    /// Readable when it ends.
    end: Option<OwnedFd>,
    is_over: bool,
}

impl Group {
    pub(crate) fn start(command: &mut Command) -> Result<Self, Error> {
        let child = command.process_group(0).spawn().map_err(|why| {
            let errno = why.raw_os_error().unwrap_or_default();
            Error::from_errno(errno)
                .during(&format!("Couldn't run {}", command.get_program().display()))
        })?;
        let pid = Pid::from_child(&child);
        let end = rustix::process::pidfd_open(pid, PidfdFlags::empty()).ok();
        Ok(Self { child, pid, end, is_over: false })
    }

    pub(crate) fn out(&mut self) -> Result<Pipe, Error> {
        Pipe::new(self.child.stdout.take().map(OwnedFd::from))
    }

    pub(crate) fn input(&mut self) -> Result<Option<OwnedFd>, Error> {
        let fd = self.child.stdin.take().map(OwnedFd::from);
        if let Some(fd) = &fd {
            rustix::fs::fcntl_setfl(fd, OFlags::NONBLOCK).map_err(error)?;
        }
        Ok(fd)
    }

    pub(crate) fn said(&mut self) -> Result<Pipe, Error> {
        Pipe::new(self.child.stderr.take().map(OwnedFd::from))
    }

    /// A signal to it and everything it started. None left is as good.
    pub(crate) fn signal(&self, signal: Signal) {
        may_fail(rustix::process::kill_process_group(self.pid, signal));
    }

    /// Has it ended? Its number stays its own until [`Self::take_end`], so a signal can't reach
    /// anybody else.
    pub(crate) fn has_ended(&self) -> Result<bool, Error> {
        let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
        match rustix::process::waitid(WaitId::Pid(self.pid), options) {
            Ok(status) => Ok(status.is_some()),
            Err(Errno::INTR) => Ok(false),
            Err(errno) => Err(error(errno)),
        }
    }

    /// How it ended, once it has.
    pub(crate) fn take_end(&mut self) -> Result<ExitStatus, Error> {
        let status = self
            .child
            .wait()
            .map_err(|why| Error::from_errno(why.raw_os_error().unwrap_or_default()))?;
        self.is_over = true;
        Ok(status)
    }

    /// Waits until one of `pipes` has something, the program ends, or `stop` is readable; at most for
    /// `time`. `true`: `stop` is.
    pub(crate) fn wait(
        &self,
        pipes: [&Pipe; 2],
        stop: Option<&dyn AsFd>,
        time: Duration,
    ) -> Result<bool, Error> {
        let mut fds = Vec::with_capacity(4);
        if let Some(stop) = stop {
            fds.push(PollFd::from_borrowed_fd(stop.as_fd(), PollFlags::IN));
        }
        let open = pipes.iter().filter_map(|pipe| pipe.fd.as_ref());
        fds.extend(open.map(|fd| PollFd::new(fd, PollFlags::IN)));
        // While a pipe is open, somebody still has something to say, whether it ended or not.
        let only_the_end = pipes.iter().all(|pipe| pipe.fd.is_none());
        let time = match &self.end {
            Some(end) if only_the_end => {
                fds.push(PollFd::new(end, PollFlags::IN));
                time
            }
            Some(_) => time,
            None => time.min(LOOK_EVERY),
        };
        match poll(&mut fds, Timespec::try_from(time).ok().as_ref()) {
            Ok(_) => {}
            Err(Errno::INTR) => return Ok(false),
            Err(errno) => return Err(error(errno)),
        }
        Ok(stop.is_some() && fds.first().is_some_and(|fd| fd.revents().contains(PollFlags::IN)))
    }
}

/// For a signal to nobody.
const fn may_fail(_: Result<(), Errno>) {}

impl Drop for Group {
    fn drop(&mut self) {
        if !self.is_over {
            self.signal(Signal::KILL);
            drop(self.child.wait());
        }
    }
}

/// What a program prints, as it comes.
#[derive(Debug)]
pub(crate) struct Pipe {
    /// `None` once everybody has closed it.
    fd: Option<OwnedFd>,
    pub(crate) got: Vec<u8>,
}

impl Pipe {
    fn new(fd: Option<OwnedFd>) -> Result<Self, Error> {
        if let Some(fd) = &fd {
            rustix::fs::fcntl_setfl(fd, OFlags::NONBLOCK).map_err(error)?;
        }
        Ok(Self { fd, got: Vec::new() })
    }

    pub(crate) const fn fd(&self) -> Option<&OwnedFd> {
        self.fd.as_ref()
    }

    pub(crate) const fn is_open(&self) -> bool {
        self.fd.is_some()
    }

    /// Reads once, if there is something. `true` if there was.
    pub(crate) fn read(&mut self) -> bool {
        let Some(fd) = &self.fd else { return false };
        self.got.reserve(CHUNK);
        match rustix::io::read(fd, rustix::buffer::spare_capacity(&mut self.got)) {
            Err(Errno::AGAIN | Errno::INTR) => false,
            Ok(0) | Err(_) => {
                self.fd = None;
                false
            }
            Ok(_) => true,
        }
    }

    /// Reads once, and keeps only the last `most` bytes of everything.
    pub(crate) fn read_tail(&mut self, most: usize) -> bool {
        let more = self.read();
        drop(self.got.drain(..self.got.len().saturating_sub(most)));
        more
    }
}
