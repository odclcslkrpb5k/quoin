//! What another machine may touch here. Quoin opens files that the other side names; this is how it
//! makes sure of where such a name leads.

use std::ffi::OsStr;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use base::{Details, Error};
use rustix::fs::{Mode, OFlags, ResolveFlags};
use rustix::io::Errno;

use crate::source::{LocalFile, SourceFile};
use crate::sys;

/// Is each part of `path`, which starts with a slash, the name of something? "", "." and ".." aren't.
fn has_plain_names(path: &[u8]) -> bool {
    path.strip_prefix(b"/")
        .is_some_and(|names| names.split(|&byte| byte == b'/').all(|name| !is_special(name)))
}

const fn is_special(name: &[u8]) -> bool {
    matches!(name, b"" | b"." | b"..")
}

/// A file or a folder that the other side was allowed, with everything in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Root(PathBuf);

impl Root {
    /// None if it isn't absolute, isn't tidy, or is the root of everything.
    #[must_use]
    pub fn new(path: &Path) -> Option<Self> {
        has_plain_names(path.as_os_str().as_bytes()).then(|| Self(path.to_owned()))
    }

    /// `path`, if it is this or in it by its text. Where it leads is seen to when it is opened.
    #[must_use]
    pub fn reach(&self, path: &Path) -> Option<Reach> {
        let root = self.0.as_os_str().as_bytes();
        let inside = path.as_os_str().as_bytes().strip_prefix(root)?;
        if !inside.is_empty() && !has_plain_names(inside) {
            return None;
        }
        let folder = self.0.parent()?.to_owned();
        Some(Reach { path: path.to_owned(), allowed_in: Some(folder) })
    }
}

/// A file of this machine that the other side named, and how far that name may lead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reach {
    path: PathBuf,
    /// If set, the way from this folder to the file may not leave it, nor lead through any link.
    allowed_in: Option<PathBuf>,
}

impl Reach {
    /// Whatever this user may open.
    #[must_use]
    pub fn anywhere(path: &Path) -> Self {
        Self { path: path.to_owned(), allowed_in: None }
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn open_as(&self, path: &Path, flags: OFlags) -> Result<OwnedFd, Errno> {
        let flags = flags | OFlags::CLOEXEC;
        let Some(folder) = &self.allowed_in else {
            return rustix::fs::open(path, flags, Mode::empty());
        };
        let way = path.strip_prefix(folder).map_err(|_elsewhere| Errno::XDEV)?;
        let base = rustix::fs::open(
            folder,
            OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
        let limits =
            ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_MAGICLINKS;
        rustix::fs::openat2(base, way, flags, Mode::empty(), limits)
    }

    /// A file's details, a link not followed.
    ///
    /// # Errors
    /// What the system says.
    pub fn details(&self) -> Result<Details, Error> {
        let file = self.open_as(&self.path, OFlags::PATH | OFlags::NOFOLLOW).map_err(sys::error)?;
        sys::details_of_open(&file).map_err(sys::error)
    }

    pub(crate) fn open_folder(&self) -> Result<OwnedFd, Errno> {
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW;
        self.open_as(&self.path, flags)
    }

    /// The folder that it is in, and its name there.
    pub(crate) fn open_parent(&self) -> Result<(OwnedFd, &OsStr), Errno> {
        let (parent, name) = sys::split(&self.path);
        let parent = match &self.allowed_in {
            // The way to the allowed folder itself may lead through links.
            Some(folder) if folder != parent => {
                let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW;
                self.open_as(parent, flags)?
            }
            Some(_) | None => sys::open_parent(parent)?,
        };
        Ok((parent, name))
    }

    /// A regular file, to read from its start.
    ///
    /// # Errors
    /// Also when it isn't a regular file.
    pub fn open(&self) -> Result<Box<dyn SourceFile>, Error> {
        // Without NONBLOCK, a pipe put in its place meanwhile would be waited for.
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK;
        let file = self.open_as(&self.path, flags).map_err(sys::error)?;
        LocalFile::of_open(file)
    }
}
