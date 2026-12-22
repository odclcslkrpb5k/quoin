//! What is known of a file, and whether it is still what it was.

use std::ffi::OsString;

/// The part of a mode that says what kind of file it is.
const TYPE_BITS: u32 = libc::S_IFMT;
/// The part of a mode that says who may do what, with setuid, setgid and sticky.
const PERMISSION_BITS: u32 = 0o7777;

/// What kind of file it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    File,
    Folder,
    Link,
    /// A pipe, a socket, a device, or what this system doesn't know.
    Special,
}

/// A file's details as a copy needs them, a link not followed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Details {
    /// The kind and the permissions, as in `st_mode`.
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    pub nlink: u64,
    pub size: u64,
    pub dev: u64,
    pub ino: u64,
    pub rdev: u64,
    /// Nanoseconds since 1970. A time too far away for that is the nearest there is.
    pub atime_ns: i64,
    pub mtime_ns: i64,
    pub ctime_ns: i64,
    /// What a link says; `None` for anything else.
    pub target: Option<OsString>,
}

impl Details {
    #[must_use]
    pub const fn kind(&self) -> Type {
        match self.mode & TYPE_BITS {
            libc::S_IFREG => Type::File,
            libc::S_IFDIR => Type::Folder,
            libc::S_IFLNK => Type::Link,
            _ => Type::Special,
        }
    }

    /// Is it of a kind that Linux has?
    #[must_use]
    pub const fn has_known_type(&self) -> bool {
        matches!(
            self.mode & TYPE_BITS,
            libc::S_IFREG
                | libc::S_IFDIR
                | libc::S_IFLNK
                | libc::S_IFCHR
                | libc::S_IFBLK
                | libc::S_IFIFO
                | libc::S_IFSOCK
        )
    }

    #[must_use]
    pub fn is_folder(&self) -> bool {
        self.kind() == Type::Folder
    }

    #[must_use]
    pub const fn permissions(&self) -> u32 {
        self.mode & PERMISSION_BITS
    }

    /// The bytes to be copied: a file's size, and nothing for the rest.
    #[must_use]
    pub fn bytes(&self) -> u64 {
        if self.kind() == Type::File { self.size } else { 0 }
    }

    /// Another name of the same file, or the same one?
    #[must_use]
    pub const fn is_same_file(&self, other: &Self) -> bool {
        self.dev == other.dev && self.ino == other.ino
    }

    #[must_use]
    pub const fn token(&self) -> Token {
        Token {
            dev: self.dev,
            ino: self.ino,
            size: self.size,
            nlink: self.nlink,
            mtime_ns: self.mtime_ns,
            ctime_ns: self.ctime_ns,
        }
    }

    #[must_use]
    pub const fn listed(&self) -> Listed {
        Listed { mode: self.mode, state: self.token() }
    }
}

/// A file's state, to tell later whether it changed. Every write changes the ctime, even one that
/// keeps the size and sets the mtime back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Token {
    pub dev: u64,
    pub ino: u64,
    pub size: u64,
    pub nlink: u64,
    pub mtime_ns: i64,
    pub ctime_ns: i64,
}

impl Token {
    /// The same file in the same state. Its other names may come and go.
    #[must_use]
    pub const fn is_same(&self, other: &Self) -> bool {
        self.dev == other.dev
            && self.ino == other.ino
            && self.size == other.size
            && self.mtime_ns == other.mtime_ns
            && self.ctime_ns == other.ctime_ns
    }
}

/// A file as it was listed for a move: only what is still like this may be deleted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Listed {
    pub mode: u32,
    pub state: Token,
}

impl Listed {
    /// Is `now` still what was listed? Every write changes the ctime, so that decides. The inode
    /// number doesn't, because FAT and exFAT may give a file a new one at any moment. A file with
    /// other links may have a new ctime if it is still the same inode: removing one of them, maybe
    /// by this move, changes it. A folder only has to be a folder: what is in it is judged one by
    /// one, and only an empty one can be removed.
    #[must_use]
    pub fn is_unchanged(&self, now: &Details) -> bool {
        let was = &self.state;
        if self.mode & TYPE_BITS != now.mode & TYPE_BITS || was.dev != now.dev {
            return false;
        }
        if now.is_folder() {
            return true;
        }
        was.size == now.size
            && was.mtime_ns == now.mtime_ns
            && (was.ctime_ns == now.ctime_ns || (was.nlink > 1 && was.ino == now.ino))
    }
}
