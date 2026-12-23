//! What waits to be sent, from any thread.

use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use base::{Error, lock};
use proto::{Message, Unsendable};
use watch::Wake;

/// With this much waiting, whoever can wait does.
const FULL: usize = 4 << 20;
/// This much waits only if the other side asks and doesn't take the answers.
const FAR_TOO_MUCH: usize = 512 << 20;
/// How often a waiting thread looks whether it is still wanted.
const LOOK_EVERY: Duration = Duration::from_millis(100);
/// What was sent is taken out once it is this much: moving the rest up costs time.
const SENT_MAX: usize = 1 << 20;

#[derive(Debug, Default)]
struct Waiting {
    bytes: Vec<u8>,
    /// How many of them are gone already.
    sent: usize,
    /// Nobody will send anything any more.
    is_closed: bool,
}

impl Waiting {
    const fn left(&self) -> usize {
        self.bytes.len().saturating_sub(self.sent)
    }
}

/// The messages to be sent. Readable, as a file, when there are new ones.
#[derive(Debug)]
pub struct Outbox {
    waiting: Mutex<Waiting>,
    /// There is room again, or it was closed.
    has_room: Condvar,
    wake: Wake,
}

impl Outbox {
    /// # Errors
    /// When there are too many open files.
    pub fn new() -> io::Result<Self> {
        Ok(Self { waiting: Mutex::default(), has_room: Condvar::new(), wake: Wake::new()? })
    }

    fn add<T>(
        &self,
        mut waiting: MutexGuard<'_, Waiting>,
        add: impl FnOnce(&mut Vec<u8>) -> T,
    ) -> T {
        if waiting.is_closed {
            waiting.bytes.clear();
        }
        let added = add(&mut waiting.bytes);
        drop(waiting);
        self.wake.wake();
        added
    }

    /// Bytes that aren't a message: the greeting.
    pub fn put_bytes(&self, bytes: &[u8]) {
        self.add(lock(&self.waiting), |all| all.extend_from_slice(bytes));
    }

    /// Never waits, so only for what has its limits.
    ///
    /// # Errors
    /// When a name or a path in it is too long to be said.
    pub fn put(&self, channel: u64, message: &Message) -> Result<(), Unsendable> {
        self.add(lock(&self.waiting), |all| proto::encode(all, channel, message))
    }

    /// Waits while much is waiting already. `None` when `is_wanted` says no, or it was closed.
    fn wait_for_room(&self, is_wanted: impl Fn() -> bool) -> Option<MutexGuard<'_, Waiting>> {
        let mut waiting = lock(&self.waiting);
        while waiting.left() >= FULL {
            if waiting.is_closed || !is_wanted() {
                return None;
            }
            let waited = self.has_room.wait_timeout(waiting, LOOK_EVERY);
            waiting = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
        Some(waiting)
    }

    /// A piece of a file. Waits while much is waiting already, whatever the other side allowed.
    pub(crate) fn put_data(
        &self,
        channel: u64,
        data: &[u8],
        is_wanted: impl Fn() -> bool,
    ) -> Result<(), Unsendable> {
        let Some(waiting) = self.wait_for_room(is_wanted) else { return Ok(()) };
        self.add(waiting, |all| proto::encode_data(all, channel, data))
    }

    /// Does the other side ask, and not take the answers?
    #[must_use]
    pub fn is_flooded(&self) -> bool {
        lock(&self.waiting).left() >= FAR_TOO_MUCH
    }

    /// The answer to what was asked on this channel; if it can't be said, that it failed.
    pub fn answer(&self, channel: u64, message: &Message) {
        if let Err(why) = self.put(channel, message) {
            let failed = Message::Failed(Error::from(why));
            // This has neither name nor path.
            self.put(channel, &failed).unwrap_or_default();
        }
    }

    /// The same, but waits while much is waiting already: for lists, however long. Gives up when
    /// `is_wanted` says no.
    pub fn answer_in_turn(&self, channel: u64, message: &Message, is_wanted: impl Fn() -> bool) {
        let has_room = self.wait_for_room(&is_wanted).is_some();
        if has_room && is_wanted() {
            self.answer(channel, message);
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        lock(&self.waiting).left() == 0
    }

    /// Writes as much as `write` takes at once.
    ///
    /// # Errors
    /// That of `write`.
    pub fn send(&self, write: impl FnOnce(&[u8]) -> io::Result<usize>) -> io::Result<()> {
        // Clear before looking: what is added from here on wakes again.
        self.wake.take();
        let mut waiting = lock(&self.waiting);
        let left = waiting.bytes.get(waiting.sent..).unwrap_or_default();
        if left.is_empty() {
            return Ok(());
        }
        let sent = waiting.sent.saturating_add(write(left)?);
        if sent >= waiting.bytes.len() {
            waiting.bytes.clear();
            waiting.bytes.shrink_to(SENT_MAX);
            waiting.sent = 0;
        } else if sent >= SENT_MAX {
            drop(waiting.bytes.drain(..sent));
            waiting.sent = 0;
        } else {
            waiting.sent = sent;
        }
        if waiting.left() < FULL {
            self.has_room.notify_all();
        }
        Ok(())
    }

    /// The other side is gone. What waits is dropped, and what comes too.
    pub fn close(&self) {
        let mut waiting = lock(&self.waiting);
        *waiting = Waiting { is_closed: true, ..Waiting::default() };
        self.has_room.notify_all();
    }
}

impl AsFd for Outbox {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.wake.as_fd()
    }
}
