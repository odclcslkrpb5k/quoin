//! What is in a folder, and what changes there.
//!
//! The watch is there before the folder is read, so nothing is missed between the two. A change is
//! told once things have been quiet for a moment, but never held back for long; and after very many,
//! or when the kernel lost some, the folder is read again instead.

use std::collections::HashSet;
use std::ffi::{CStr, OsStr, OsString};
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use base::{Entry, EntryKind, Scan};
use rustix::fs::inotify::{ReadFlags, WatchFlags};
use rustix::fs::{AtFlags, CWD, FileType, Mode, OFlags, RawDir, Statx, StatxFlags};
use rustix::io::Errno;
use rustix::path::Arg;

use crate::Stop;
use crate::hub::Watcher;
use crate::wake::wait;

/// Entries in the first chunk: few, so that a window has something to draw at once.
const FIRST_CHUNK: usize = 256;
/// And in the later ones.
const CHUNK: usize = 8192;
/// Bytes of a folder's listing read at a time, as glibc does.
const LISTING_CHUNK: usize = 32 << 10;
/// A change is told when nothing else happened for so long...
const QUIET: Duration = Duration::from_millis(10);
/// ...or when this much time has passed.
const DELAY_MAX: Duration = Duration::from_millis(50);
/// Nanoseconds in a second.
const NS_PER_S: i64 = 1_000_000_000;

/// How much is remembered before the folder is read again instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Names that changed.
    pub names: usize,
    /// Events that wait.
    pub events: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self { names: 4096, events: 16384 }
    }
}

/// A watch on a folder. Dropped: it stops soon, having told whatever it is telling just then.
#[derive(Debug)]
pub struct FolderWatch(Arc<Stop>);

impl Drop for FolderWatch {
    fn drop(&mut self) {
        self.0.set();
    }
}

/// Tells what is in `folder`, and what changes there until the watch is dropped. After `Failed` and
/// `Gone` nothing more comes. Where a folder can't be watched, it is still listed once.
///
/// # Errors
/// When there are too many threads or open files.
pub fn watch_folder(
    folder: &Path,
    tell: impl FnMut(Scan) + Send + 'static,
) -> io::Result<FolderWatch> {
    watch_folder_within(folder, Limits::default(), tell)
}

/// The same with other limits, for tests.
///
/// # Errors
/// When there are too many threads or open files.
pub fn watch_folder_within(
    folder: &Path,
    limits: Limits,
    tell: impl FnMut(Scan) + Send + 'static,
) -> io::Result<FolderWatch> {
    let stop = Arc::new(Stop::new()?);
    let watch = FolderWatch(Arc::clone(&stop));
    let mut scanner = Scanner { path: folder.to_owned(), limits, stop, tell };
    thread::Builder::new().name("folder".to_owned()).spawn(move || scanner.work())?;
    Ok(watch)
}

/// Nanoseconds since 1970; a time too far away for that is the nearest there is.
fn mtime_ns(of: &Statx) -> i64 {
    let time = of.stx_mtime;
    let all = time.tv_sec.checked_mul(NS_PER_S);
    let all = all.and_then(|all| all.checked_add(i64::from(time.tv_nsec)));
    all.unwrap_or(if time.tv_sec < 0 { i64::MIN } else { i64::MAX })
}

const fn kind_of(of: FileType) -> EntryKind {
    match of {
        FileType::Directory => EntryKind::Folder,
        FileType::CharacterDevice => EntryKind::CharDevice,
        FileType::BlockDevice => EntryKind::BlockDevice,
        FileType::Fifo => EntryKind::Pipe,
        FileType::Socket => EntryKind::Socket,
        // Of a link, only when nothing else is known of it.
        FileType::Symlink => EntryKind::BrokenLink,
        FileType::RegularFile | FileType::Unknown => EntryKind::File,
    }
}

/// `name` in `folder`, as it is now; `None` when it isn't there. `hint`: what the listing said of it.
fn entry(folder: &OwnedFd, name: &OsStr, hint: FileType) -> Option<Entry> {
    // Nothing is mounted for this, and no other machine is asked again for what it said before.
    let flags = AtFlags::NO_AUTOMOUNT | AtFlags::STATX_DONT_SYNC;
    let want = StatxFlags::TYPE | StatxFlags::MODE | StatxFlags::MTIME | StatxFlags::SIZE;
    let ask = |more| rustix::fs::statx(folder, name, flags | more, want);
    let mut entry = Entry {
        name: name.to_owned(),
        kind: kind_of(hint),
        is_link: false,
        is_unreadable: false,
        is_executable: false,
        size: 0,
        mtime_ns: 0,
    };
    let own = match ask(AtFlags::SYMLINK_NOFOLLOW) {
        Ok(own) => own,
        Err(Errno::NOENT | Errno::NOTDIR) => return None,
        Err(_) => return Some(Entry { is_unreadable: true, ..entry }),
    };
    entry.is_link = FileType::from_raw_mode(u32::from(own.stx_mode)) == FileType::Symlink;
    let of = if entry.is_link { ask(AtFlags::empty()) } else { Ok(own) };
    let Ok(of) = of else {
        return Some(Entry { kind: EntryKind::BrokenLink, mtime_ns: mtime_ns(&own), ..entry });
    };
    entry.kind = kind_of(FileType::from_raw_mode(u32::from(of.stx_mode)));
    entry.is_executable = entry.kind == EntryKind::File && of.stx_mode & 0o111 != 0;
    entry.size = of.stx_size;
    entry.mtime_ns = mtime_ns(&of);
    Some(entry)
}

/// What this user could still write there. Asked on this thread, because a dead network drive may
/// take its time.
fn free_space(folder: &OwnedFd) -> Option<u64> {
    let of = rustix::fs::fstatvfs(folder).ok()?;
    Some(of.f_bavail.saturating_mul(of.f_frsize))
}

fn open_folder(at: impl AsFd, path: impl Arg) -> Result<OwnedFd, Errno> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    rustix::fs::openat(at, path, flags, Mode::empty())
}

/// Is the open folder still the one at `path`? Not if it was deleted, moved, or replaced.
fn is_still_here(path: &Path, folder: &OwnedFd) -> bool {
    let Ok(held) = rustix::fs::fstat(folder) else { return false };
    if held.st_nlink == 0 {
        return false;
    }
    match rustix::fs::stat(path) {
        Ok(there) => (there.st_dev, there.st_ino) == (held.st_dev, held.st_ino),
        // Something else keeps it from being looked at: no reason to think it is gone.
        Err(errno) => !matches!(errno, Errno::NOENT | Errno::NOTDIR),
    }
}

/// The eyes on a folder.
struct Eyes {
    watcher: Watcher,
    /// The number of the folder's own watch.
    own: i32,
    /// And of the one on the folder it is in, which alone tells reliably that it is deleted or
    /// moved: while somebody has a deleted folder open, as we do, it isn't quite gone, and says
    /// nothing itself.
    above: Option<i32>,
}

impl Eyes {
    fn open(path: &Path, most: usize) -> Option<Self> {
        let what = WatchFlags::CREATE
            | WatchFlags::DELETE
            | WatchFlags::MOVED_FROM
            | WatchFlags::MOVED_TO
            | WatchFlags::ATTRIB
            | WatchFlags::CLOSE_WRITE
            | WatchFlags::MODIFY
            | WatchFlags::DELETE_SELF
            | WatchFlags::MOVE_SELF
            | WatchFlags::ONLYDIR;
        let above = WatchFlags::DELETE | WatchFlags::MOVED_FROM | WatchFlags::ONLYDIR;
        let mut watcher = Watcher::new(most).ok()?;
        let own = watcher.add(path, what).ok()?;
        // Without it, a deletion is noticed later. The same one, if a folder is mounted in itself.
        let above = path.parent().and_then(|parent| watcher.add(parent, above).ok());
        Some(Self { watcher, own, above: above.filter(|&above| above != own) })
    }
}

/// What happened since the last time something was told.
#[derive(Debug, Default)]
struct Pending {
    names: HashSet<OsString>,
    /// Too much, or not all of it is known: read the folder again.
    is_incomplete: bool,
    is_gone: bool,
    /// Something happened that may mean it is gone.
    may_be_gone: bool,
}

impl Pending {
    fn collect(&mut self, eyes: &Eyes, path: &Path, limits: Limits) {
        let news = eyes.watcher.take();
        if news.is_incomplete {
            self.is_incomplete = true;
            self.may_be_gone = true;
        }
        for event in news.events {
            if Some(event.watch) == eyes.above {
                // The others in there are no concern of ours.
                let is_leaving = event.what.intersects(ReadFlags::DELETE | ReadFlags::MOVED_FROM);
                self.may_be_gone |= is_leaving && event.name.as_deref() == path.file_name();
                continue;
            }
            if event.watch != eyes.own {
                continue;
            }
            let gone = ReadFlags::DELETE_SELF
                | ReadFlags::MOVE_SELF
                | ReadFlags::UNMOUNT
                | ReadFlags::IGNORED;
            self.is_gone |= event.what.intersects(gone);
            match event.name {
                None => self.may_be_gone |= event.what.contains(ReadFlags::ATTRIB),
                Some(_) if self.is_incomplete => {}
                Some(_) if self.names.len() >= limits.names => self.is_incomplete = true,
                Some(name) => {
                    self.names.insert(name);
                }
            }
        }
    }
}

/// The scanner was stopped, or has said its last.
struct Ended;

struct Scanner<T> {
    path: PathBuf,
    limits: Limits,
    stop: Arc<Stop>,
    tell: T,
}

impl<T: FnMut(Scan)> Scanner<T> {
    fn tell(&mut self, what: Scan) {
        if !self.stop.is_set() {
            (self.tell)(what);
        }
    }

    fn fail(&mut self, errno: Errno) -> Ended {
        let errno = u16::try_from(errno.raw_os_error()).unwrap_or_default();
        self.tell(Scan::Failed(errno));
        Ended
    }

    fn work(&mut self) {
        let eyes = Eyes::open(&self.path, self.limits.events);
        match open_folder(CWD, &self.path) {
            Ok(folder) => {
                let read = self.read_all(&folder, eyes.is_some());
                if let (Ok(()), Some(eyes)) = (read, eyes) {
                    self.follow(&folder, &eyes);
                }
            }
            Err(errno) => {
                self.fail(errno);
            }
        }
    }

    /// Tells everything that is in the folder.
    fn read_all(&mut self, folder: &OwnedFd, is_live: bool) -> Result<(), Ended> {
        // Opened anew each time: the place where the last listing ended belongs to the old one.
        let listing = open_folder(folder, c".").map_err(|errno| self.fail(errno))?;
        let mut buffer = Vec::with_capacity(LISTING_CHUNK);
        let mut names = RawDir::new(listing, buffer.spare_capacity_mut());
        let mut entries = Vec::with_capacity(FIRST_CHUNK);
        let (mut is_first, mut most) = (true, FIRST_CHUNK);
        while let Some(next) = names.next() {
            if self.stop.is_set() {
                return Err(Ended);
            }
            let found = match &next {
                Ok(next) if is_dots(next.file_name()) => continue,
                Ok(next) => {
                    entry(folder, OsStr::from_bytes(next.file_name().to_bytes()), next.file_type())
                }
                Err(Errno::INTR) => continue,
                // What was read is better than nothing, and the next change may bring the rest.
                Err(_) => break,
            };
            entries.extend(found);
            if entries.len() >= most {
                let entries = std::mem::take(&mut entries);
                self.tell(Scan::Chunk { is_first, is_last: false, is_live, free: None, entries });
                (is_first, most) = (false, CHUNK);
            }
        }
        let free = free_space(folder);
        self.tell(Scan::Chunk { is_first, is_last: true, is_live, free, entries });
        Ok(())
    }

    /// Tells what became of the names that something happened to.
    fn tell_changes(&mut self, folder: &OwnedFd, names: HashSet<OsString>) {
        let (mut removed, mut entries) = (Vec::new(), Vec::new());
        for name in names {
            match entry(folder, &name, FileType::Unknown) {
                Some(entry) => entries.push(entry),
                None => removed.push(name),
            }
        }
        if !removed.is_empty() || !entries.is_empty() {
            self.tell(Scan::Change { free: free_space(folder), removed, entries });
        }
    }

    fn follow(&mut self, folder: &OwnedFd, eyes: &Eyes) {
        let news = eyes.watcher.as_fd();
        loop {
            let stop = Arc::clone(&self.stop);
            wait(&[stop.as_fd(), news], None);
            let mut pending = Pending::default();
            pending.collect(eyes, &self.path, self.limits);
            let latest = Instant::now().checked_add(DELAY_MAX);
            while !pending.is_gone && !pending.is_incomplete && !self.stop.is_set() {
                let end = Instant::now().checked_add(QUIET).min(latest);
                wait(&[stop.as_fd(), news], end);
                if end.is_none_or(|end| Instant::now() >= end) {
                    break;
                }
                pending.collect(eyes, &self.path, self.limits);
            }
            if self.stop.is_set() {
                return;
            }
            if pending.is_incomplete {
                // Reading it all makes up for what has come until now, but not for being deleted.
                pending.collect(eyes, &self.path, self.limits);
            }
            if pending.is_gone || (pending.may_be_gone && !is_still_here(&self.path, folder)) {
                self.tell(Scan::Gone);
                return;
            }
            if !pending.is_incomplete {
                self.tell_changes(folder, pending.names);
            } else if self.read_all(folder, true).is_err() {
                return;
            }
        }
    }
}

fn is_dots(name: &CStr) -> bool {
    matches!(name.to_bytes(), b"." | b"..")
}
