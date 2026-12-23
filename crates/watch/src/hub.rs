//! One inotify instance for the whole process, as a user may have only 128 of them, and folders are
//! many. A thread reads it and hands the events to whoever watches that folder.
//!
//! The kernel gives a folder one watch, however many look at it: so masks are added up, everybody
//! gets events they didn't ask for, and the watch goes when the last one leaves.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use base::lock;
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
use rustix::fs::{Mode, OFlags};
use rustix::io::Errno;

use crate::Wake;

/// How much is read from the kernel at a time: some hundred events.
const CHUNK: usize = 64 << 10;

/// Something happened in or to a watched folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Event {
    /// The number of the watch.
    pub(crate) watch: i32,
    pub(crate) what: ReadFlags,
    /// Of what is in the folder; `None` when it is about the folder itself.
    pub(crate) name: Option<OsString>,
}

/// What came for one watcher.
#[derive(Debug, Default)]
pub(crate) struct News {
    pub(crate) events: Vec<Event>,
    /// There were more, which are lost.
    pub(crate) is_incomplete: bool,
}

#[derive(Debug)]
struct Inbox {
    /// Events that may wait.
    most: usize,
    wake: Wake,
    news: Mutex<News>,
}

impl Inbox {
    /// `None`: some are lost.
    fn put(&self, event: Option<Event>) {
        let mut news = lock(&self.news);
        let was_empty = news.events.is_empty() && !news.is_incomplete;
        match event {
            Some(event) if news.events.len() < self.most => news.events.push(event),
            Some(_) | None => news.is_incomplete = true,
        }
        drop(news);
        if was_empty {
            self.wake.wake();
        }
    }
}

#[derive(Debug)]
struct Hub {
    inotify: Arc<OwnedFd>,
    /// Who looks at each watch.
    readers: HashMap<i32, Vec<Arc<Inbox>>>,
}

/// Started by the first watch, and there until the process ends.
static HUB: Mutex<Option<Hub>> = Mutex::new(None);

impl Hub {
    fn start() -> Result<Self, Errno> {
        let inotify = Arc::new(inotify::init(CreateFlags::CLOEXEC)?);
        let its = Arc::clone(&inotify);
        let thread = thread::Builder::new().name("inotify".to_owned());
        match thread.spawn(move || hand_out(&its)) {
            Ok(_runs_for_ever) => Ok(Self { inotify, readers: HashMap::new() }),
            Err(_) => Err(Errno::AGAIN),
        }
    }

    fn everyone_lost_some(&self) {
        self.readers.values().flatten().for_each(|inbox| inbox.put(None));
    }

    fn give(&mut self, watch: i32, what: ReadFlags, name: Option<&OsStr>) {
        if what.contains(ReadFlags::QUEUE_OVERFLOW) {
            self.everyone_lost_some();
            return;
        }
        // A watch that nobody has any more may still have had events on the way.
        for inbox in self.readers.get(&watch).into_iter().flatten() {
            inbox.put(Some(Event { watch, what, name: name.map(OsStr::to_owned) }));
        }
        if what.contains(ReadFlags::IGNORED) {
            self.readers.remove(&watch); // the kernel has dropped it
        }
    }
}

/// The hub's thread.
fn hand_out(inotify: &OwnedFd) {
    let mut chunk = Vec::with_capacity(CHUNK);
    let mut events = inotify::Reader::new(inotify, chunk.spare_capacity_mut());
    loop {
        // The lock is taken after an event was read. Whoever adds a watch has it from before the
        // kernel knows the watch, so its first event finds its reader.
        match events.next() {
            Ok(event) => {
                let name = event.file_name().map(|name| OsStr::from_bytes(name.to_bytes()));
                if let Some(hub) = lock(&HUB).as_mut() {
                    hub.give(event.wd(), event.events(), name);
                }
            }
            Err(Errno::INTR) => {}
            Err(_) => {
                // No memory, for one. What was missed is unknown: everybody looks again.
                if let Some(hub) = lock(&HUB).as_ref() {
                    hub.everyone_lost_some();
                }
                thread::sleep(Duration::from_secs(1));
            }
        }
    }
}

/// Somebody who watches. Readable when there is news.
#[derive(Debug)]
pub(crate) struct Watcher {
    inbox: Arc<Inbox>,
    watches: Vec<i32>,
}

impl Watcher {
    /// `most`: the events that may wait for it.
    pub(crate) fn new(most: usize) -> io::Result<Self> {
        let inbox = Inbox { most, wake: Wake::new()?, news: Mutex::default() };
        Ok(Self { inbox: Arc::new(inbox), watches: Vec::new() })
    }

    /// Watches a folder too. Gives the number of the watch, which is the same for the same folder.
    pub(crate) fn add(&mut self, folder: &Path, what: WatchFlags) -> Result<i32, Errno> {
        // Looked up before the lock: on a dead network drive that takes for ever, and nobody else
        // should have to wait for it.
        let flags = OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC;
        let found = rustix::fs::open(folder, flags, Mode::empty())?;
        let path = format!("/proc/self/fd/{}", found.as_raw_fd());
        let mut hub = lock(&HUB);
        let hub = match &mut *hub {
            Some(hub) => hub,
            none => none.insert(Hub::start()?),
        };
        let watch = inotify::add_watch(&hub.inotify, &path, what | WatchFlags::MASK_ADD)?;
        let readers = hub.readers.entry(watch).or_default();
        if !readers.iter().any(|inbox| Arc::ptr_eq(inbox, &self.inbox)) {
            readers.push(Arc::clone(&self.inbox));
            self.watches.push(watch);
        }
        Ok(watch)
    }

    pub(crate) fn take(&self) -> News {
        // First: what comes in between is taken now, and only wakes once for nothing.
        self.inbox.wake.take();
        std::mem::take(&mut *lock(&self.inbox.news))
    }
}

impl AsFd for Watcher {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.inbox.wake.as_fd()
    }
}

/// For a watch that the kernel may have dropped by itself.
const fn may_fail(_: Result<(), Errno>) {}

impl Drop for Watcher {
    fn drop(&mut self) {
        let mut hub = lock(&HUB);
        let Some(hub) = hub.as_mut() else { return };
        for watch in &self.watches {
            let Some(readers) = hub.readers.get_mut(watch) else { continue };
            readers.retain(|inbox| !Arc::ptr_eq(inbox, &self.inbox));
            if readers.is_empty() {
                hub.readers.remove(watch);
                may_fail(inotify::remove_watch(&hub.inotify, *watch));
            }
        }
    }
}
