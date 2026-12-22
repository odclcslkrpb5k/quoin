//! Waking a thread that waits for files.

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rustix::event::{EventfdFlags, PollFd, PollFlags, Timespec, eventfd, poll};
use rustix::io::Errno;

/// Something to wait for that another thread can make readable.
#[derive(Debug)]
pub struct Wake(OwnedFd);

impl Wake {
    /// # Errors
    /// When there are too many open files.
    pub fn new() -> io::Result<Self> {
        Ok(Self(eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)?))
    }

    /// Makes it readable. It can only fail where it is readable already.
    pub fn wake(&self) {
        while rustix::io::write(&self.0, &1_u64.to_ne_bytes()) == Err(Errno::INTR) {}
    }

    /// Was it readable? It isn't any more.
    #[expect(clippy::must_use_candidate, reason = "making it unreadable is mostly the point")]
    pub fn take(&self) -> bool {
        loop {
            match rustix::io::read(&self.0, &mut [0; 8]) {
                Err(Errno::INTR) => {}
                read => return read.is_ok(),
            }
        }
    }
}

impl AsFd for Wake {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

/// Tells a thread to stop, once and for all.
#[derive(Debug)]
pub struct Stop {
    is_set: AtomicBool,
    wake: Wake,
}

impl Stop {
    /// # Errors
    /// When there are too many open files.
    pub fn new() -> io::Result<Self> {
        Ok(Self { is_set: AtomicBool::new(false), wake: Wake::new()? })
    }

    pub fn set(&self) {
        self.is_set.store(true, Ordering::Release);
        self.wake.wake();
    }

    #[must_use]
    pub fn is_set(&self) -> bool {
        self.is_set.load(Ordering::Acquire)
    }
}

/// Readable once it is set.
impl AsFd for Stop {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.wake.as_fd()
    }
}

/// Waits until one of `fds` is readable, until `end` at most. When it can't even wait, it says so at
/// once, and the caller finds nothing there.
pub(crate) fn wait(fds: &[BorrowedFd<'_>], end: Option<Instant>) {
    let mut fds: Vec<PollFd<'_>> =
        fds.iter().map(|fd| PollFd::from_borrowed_fd(*fd, PollFlags::IN)).collect();
    loop {
        let left = end.map(|end| end.saturating_duration_since(Instant::now()));
        let left = left.and_then(|left| Timespec::try_from(left).ok());
        match poll(&mut fds, left.as_ref()) {
            Err(Errno::INTR) => {}
            Ok(_) => return,
            Err(_) => {
                // No memory: not a reason to use a whole processor.
                std::thread::sleep(Duration::from_millis(100));
                return;
            }
        }
    }
}
