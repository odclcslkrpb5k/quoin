//! A clock that goes on while the machine sleeps.

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::time::Duration;

use rustix::time::{
    ClockId, Itimerspec, TimerfdClockId, TimerfdFlags, TimerfdTimerFlags, Timespec, clock_gettime,
    timerfd_create, timerfd_settime,
};

/// How long the machine has slept since it was started.
pub(crate) fn time_asleep() -> Duration {
    // The second doesn't count sleep. Read first, so that the difference is never too small.
    let awake = clock_gettime(ClockId::Monotonic);
    let all = clock_gettime(ClockId::Boottime);
    let since_start = |time| Duration::try_from(time).unwrap_or_default();
    since_start(all).saturating_sub(since_start(awake))
}

/// Readable every so often; right after the machine woke, if it was time while it slept.
#[derive(Debug)]
pub(crate) struct Ticks(OwnedFd);

impl Ticks {
    pub(crate) fn every(time: Duration) -> io::Result<Self> {
        let flags = TimerfdFlags::CLOEXEC | TimerfdFlags::NONBLOCK;
        let timer = timerfd_create(TimerfdClockId::Boottime, flags)?;
        let time = Timespec::try_from(time).map_err(|_too_long| io::ErrorKind::InvalidInput)?;
        let every = Itimerspec { it_interval: time, it_value: time };
        timerfd_settime(&timer, TimerfdTimerFlags::empty(), &every)?;
        Ok(Self(timer))
    }

    /// Was it time?
    pub(crate) fn take(&self) -> bool {
        rustix::io::read(&self.0, &mut [0; 8]).is_ok()
    }
}

impl AsFd for Ticks {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_time_once_and_then_not_until_the_next() {
        // Long enough that the second time doesn't come while this looks.
        let ticks = Ticks::every(Duration::from_millis(500)).unwrap();
        assert!(!ticks.take(), "not yet");
        std::thread::sleep(Duration::from_millis(600));
        assert!(ticks.take());
        assert!(!ticks.take(), "that was it");
    }
}
