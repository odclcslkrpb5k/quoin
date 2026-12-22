//! Where a copy reads from: this machine, or another one.

use std::ffi::OsString;
use std::fs::File;
use std::os::fd::{AsFd, BorrowedFd};
use std::path::{Path, PathBuf};

use base::{Details, Error, Kind, Token, Type};
use rustix::fs::{CWD, Mode, OFlags};
use rustix::io::Errno;

use crate::sys::{self, Walk};

/// Something in a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub name: OsString,
    /// `None` when they couldn't be read: the copy asks again, and tells that one's error.
    pub details: Option<Details>,
}

/// Where a copy reads from. Paths are that machine's. Every call may block; another machine's answers
/// `Cancelled` when the user cancels while it waits.
pub trait Source {
    /// This machine. Then the owner, ACLs and other attributes are kept, as `cp -a` does, and "the
    /// same file" can be told. None of that travels from another machine: numbers of owners and
    /// ACLs mean other people there. Nor do setuid, setgid and sticky.
    fn is_local(&self) -> bool;

    /// A file's details, a link not followed.
    ///
    /// # Errors
    /// What the system says.
    fn details(&mut self, path: &Path) -> Result<Details, Error>;

    /// What is in a folder, each once.
    ///
    /// # Errors
    /// When it can't be read to its end.
    fn list(&mut self, path: &Path) -> Result<Vec<Item>, Error>;

    /// A regular file, to read from its start.
    ///
    /// # Errors
    /// Also when it isn't a regular file (any more).
    fn open(&mut self, path: &Path) -> Result<Box<dyn SourceFile>, Error>;

    /// Once a move's copy is safely stored: deletes what was given to the move as `path`, but only
    /// what is as it was when it was listed. Not asked of this machine.
    ///
    /// # Errors
    /// When anything was kept.
    fn remove(&mut self, path: &Path) -> Result<(), Error>;

    /// `path` with every link followed. A file opened to edit is saved back there.
    ///
    /// # Errors
    /// What the system says.
    fn resolve(&mut self, path: &Path) -> Result<PathBuf, Error>;
}

/// An open file of a [`Source`].
pub trait SourceFile {
    /// The next bytes; 0 at the end.
    ///
    /// # Errors
    /// Another machine's file that changed while it was read fails here, at the end.
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, Error>;

    /// This machine's own descriptor, for what is faster or only possible with one.
    fn fd(&self) -> Option<BorrowedFd<'_>>;

    /// Once `read` gave 0: the file as it was read. `None` when it changed meanwhile.
    fn state(&self) -> Option<Token>;
}

/// What is in a folder of this machine, with all details, handed to `each` in parts of `size` at most.
///
/// # Errors
/// When it can't be read to its end, or the details of something in it can't be: what `each` got is
/// worth nothing then, because whoever moves a folder deletes what they were told of.
pub fn list_in_parts(
    path: &Path,
    size: usize,
    each: &mut dyn FnMut(Vec<(OsString, Details)>),
) -> Result<(), Error> {
    let folder = sys::open_folder_at(CWD, path).map_err(sys::error)?;
    let mut part = Vec::new();
    let read = sys::each_name(&folder, |name| {
        match sys::details_at(&folder, name) {
            Err(Errno::NOENT) => return Ok(()), // gone meanwhile
            details => part.push((sys::name_of(name).to_owned(), details?)),
        }
        if part.len() >= size {
            each(std::mem::take(&mut part));
        }
        Ok(())
    });
    match read {
        Ok(()) => {
            each(part);
            Ok(())
        }
        Err(Walk::Read(errno) | Walk::Ended(errno)) => Err(sys::error(errno)),
    }
}

/// This machine.
#[derive(Clone, Copy, Debug, Default)]
pub struct Local;

#[derive(Debug)]
struct LocalFile {
    file: File,
    opened: Token,
}

fn state_of(file: &File) -> Result<Details, Errno> {
    rustix::fs::fstat(file).map(|st| sys::details_of(&st))
}

impl Source for Local {
    fn is_local(&self) -> bool {
        true
    }

    fn details(&mut self, path: &Path) -> Result<Details, Error> {
        sys::details(path)
    }

    fn list(&mut self, path: &Path) -> Result<Vec<Item>, Error> {
        let folder = sys::open_folder_at(CWD, path).map_err(sys::error)?;
        let mut items = Vec::new();
        let read = sys::each_name(&folder, |name| {
            let details = match sys::details_at(&folder, name) {
                Err(Errno::NOENT) => return Ok::<(), Error>(()), // gone meanwhile
                details => details.ok(),
            };
            items.push(Item { name: sys::name_of(name).to_owned(), details });
            Ok(())
        });
        match read {
            Ok(()) => Ok(items),
            Err(Walk::Read(errno)) => Err(sys::error(errno)),
            Err(Walk::Ended(error)) => Err(error),
        }
    }

    fn open(&mut self, path: &Path) -> Result<Box<dyn SourceFile>, Error> {
        // Without NONBLOCK, a pipe put in its place meanwhile would be waited for.
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let file = File::from(rustix::fs::open(path, flags, Mode::empty()).map_err(sys::error)?);
        let opened = state_of(&file).map_err(sys::error)?;
        if opened.kind() != Type::File {
            return Err(Error::new(Kind::NotRegularFile, "It is no longer a file"));
        }
        Ok(Box::new(LocalFile { file, opened: opened.token() }))
    }

    fn remove(&mut self, _path: &Path) -> Result<(), Error> {
        // A move here renames, or copies and deletes (moving.rs).
        Err(Error::new(Kind::NotSupported, "Not on this machine"))
    }

    fn resolve(&mut self, path: &Path) -> Result<PathBuf, Error> {
        std::fs::canonicalize(path).map_err(|why| sys::io_error(&why))
    }
}

impl SourceFile for LocalFile {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, Error> {
        loop {
            match rustix::io::read(&self.file, &mut *buf) {
                Err(Errno::INTR) => {}
                read => return read.map_err(sys::error),
            }
        }
    }

    fn fd(&self) -> Option<BorrowedFd<'_>> {
        Some(self.file.as_fd())
    }

    fn state(&self) -> Option<Token> {
        let now = state_of(&self.file).ok()?.token();
        now.is_same(&self.opened).then_some(now)
    }
}
