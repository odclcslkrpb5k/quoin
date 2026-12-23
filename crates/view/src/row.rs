//! One line of a folder's listing, ready to be sorted and drawn.

use std::borrow::Cow;
use std::ffi::OsStr;
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};

use base::{Entry, EntryKind, Scan, to_name, to_shown, with_unseen};
use logic::{TypeId, TypeTable, sort_key};

/// A folder or file in a listing. There may be hundreds of thousands, so it is small: one
/// allocation, and what can be worked out from the name isn't kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Its name, and then its sort key unless that is the same.
    text: Box<[u8]>,
    name_len: u16,
    pub type_id: TypeId,
    pub kind: EntryKind,
    pub is_link: bool,
    /// Its size and time couldn't be read.
    pub is_unreadable: bool,
    pub is_executable: bool,
    pub size: u64,
    pub mtime_ns: i64,
}

impl Row {
    /// Works out its type and its place among others. This is most of the work of showing a
    /// folder: to be done where the listing is read, and not in the window.
    #[must_use]
    pub fn new(entry: Entry, types: &TypeTable) -> Self {
        let type_id = types.of(&entry.name, entry.kind, entry.is_executable);
        let mut text = entry.name.into_vec();
        let key = match str::from_utf8(&text) {
            Ok(shown) => sort_key(shown),
            Err(_) => sort_key(&to_shown(&text)),
        };
        // A name is at most 255 bytes.
        let name_len = u16::try_from(text.len()).unwrap_or(u16::MAX);
        if key.as_bytes() != text {
            text.extend_from_slice(key.as_bytes());
        }
        Self {
            text: text.into(),
            name_len,
            type_id,
            kind: entry.kind,
            is_link: entry.is_link,
            is_unreadable: entry.is_unreadable,
            is_executable: entry.is_executable,
            size: entry.size,
            mtime_ns: entry.mtime_ns,
        }
    }

    fn parts(&self) -> (&[u8], &[u8]) {
        self.text.split_at_checked(self.name_len.into()).unwrap_or((&self.text, b""))
    }

    #[must_use]
    pub fn name(&self) -> &OsStr {
        OsStr::from_bytes(self.parts().0)
    }

    /// The name as text, with a replacement for what isn't.
    #[must_use]
    pub fn shown(&self) -> Cow<'_, str> {
        let name = self.parts().0;
        str::from_utf8(name).map_or_else(|_| to_name(name).into(), with_unseen)
    }

    /// For `natural_compare`.
    #[must_use]
    pub fn key(&self) -> &[u8] {
        match self.parts() {
            (name, b"") => name,
            (_, key) => key,
        }
    }

    #[must_use]
    pub fn is_folder(&self) -> bool {
        self.kind == EntryKind::Folder
    }

    /// Is it left out unless hidden files are asked for: ".name", or a backup "name~"?
    #[must_use]
    pub fn is_hidden(&self) -> bool {
        let name = self.parts().0;
        name.starts_with(b".") || name.ends_with(b"~")
    }
}

/// What a folder's watcher said, with its entries made into rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Update {
    /// A part of everything in the folder.
    Chunk { is_first: bool, is_last: bool, is_live: bool, free: Option<u64>, rows: Vec<Row> },
    /// What is no longer there, and then what is new or different.
    Change { free: Option<u64>, removed: Vec<std::ffi::OsString>, rows: Vec<Row> },
    /// It can't be read: an errno.
    Failed(u16),
    /// It was deleted, moved, or is on a disk that was removed.
    Gone,
}

impl Update {
    /// To be called where `scan` arrives, and not in the window.
    #[must_use]
    pub fn new(scan: Scan, types: &TypeTable) -> Self {
        let rows =
            |entries: Vec<Entry>| entries.into_iter().map(|entry| Row::new(entry, types)).collect();
        match scan {
            Scan::Chunk { is_first, is_last, is_live, free, entries } => {
                Self::Chunk { is_first, is_last, is_live, free, rows: rows(entries) }
            }
            Scan::Change { free, removed, entries } => {
                Self::Change { free, removed, rows: rows(entries) }
            }
            Scan::Failed(errno) => Self::Failed(errno),
            Scan::Gone => Self::Gone,
        }
    }
}
