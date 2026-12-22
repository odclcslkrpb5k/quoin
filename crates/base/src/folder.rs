//! What a folder's window is told: what is in the folder, and what changes in it.

use std::ffi::OsString;

/// What an entry is. For a link, what it leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Folder,
    CharDevice,
    BlockDevice,
    Pipe,
    Socket,
    /// A link to something that isn't there.
    BrokenLink,
}

/// One thing in a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: OsString,
    pub kind: EntryKind,
    /// It is a link itself, and the rest is of what it leads to.
    pub is_link: bool,
    /// Its details couldn't be read: size and time are unknown.
    pub is_unreadable: bool,
    /// A file that somebody may run.
    pub is_executable: bool,
    pub size: u64,
    pub mtime_ns: i64,
}

/// What a folder's watcher says. First come the chunks of a snapshot, the last marked `is_last`,
/// then any number of changes; a new snapshot may follow at any time. `Failed` and `Gone` are the
/// end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scan {
    /// A part of a snapshot, which is everything in the folder.
    Chunk {
        is_first: bool,
        is_last: bool,
        /// Changes will be told as they happen.
        is_live: bool,
        /// Bytes that this user could still write there.
        free: Option<u64>,
        entries: Vec<Entry>,
    },
    /// What is no longer there, and then what is new or different.
    Change { free: Option<u64>, removed: Vec<OsString>, entries: Vec<Entry> },
    /// The folder can't be read: an errno.
    Failed(u16),
    /// The folder was deleted, moved, or is on a disk that was removed.
    Gone,
}
