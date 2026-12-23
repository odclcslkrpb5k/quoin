//! Deleting. Both ways walk by open folders and never through a link: one deletes everything, the
//! other only what is still as it was when a move copied it.

use std::ffi::{CStr, CString, OsStr};
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use base::{Details, Error, Kind};
use rustix::fs::AtFlags;
use rustix::io::Errno;

use crate::DEPTH_MAX;
use crate::reach::Reach;
use crate::run::{Flow, Run, Stop, too_deep};
use crate::sys::{self, Walk};

/// The name of a folder's entry as the system wants it.
fn c_name(name: &OsStr) -> Result<CString, Errno> {
    CString::new(name.as_bytes()).map_err(|_has_zero| Errno::INVAL)
}

impl Run<'_> {
    /// Deletes `path` for good, and everything in it.
    pub(crate) fn delete(&mut self, path: &Path) -> Flow {
        let (folder, name) = sys::split(path);
        let opened = c_name(name).and_then(|name| Ok((sys::open_parent(folder)?, name)));
        match opened {
            Ok((parent, name)) => self.delete_at(&parent, &name, &mut path.to_owned(), 0),
            Err(errno) => self.failed(path, "Can't delete", sys::error(errno)),
        }
    }

    fn delete_at(&mut self, parent: &OwnedFd, name: &CStr, path: &mut PathBuf, depth: u32) -> Flow {
        self.check()?;
        if depth > DEPTH_MAX {
            return self.too_deep(path);
        }
        let deleted = match sys::state_at(parent, name) {
            Err(Errno::NOENT) => return Ok(()),
            Err(errno) => Err(errno),
            Ok(details) if details.is_folder() => match sys::open_same_disk(parent, name) {
                Err(Errno::XDEV) => {
                    let text = format!("Another disk is mounted at {}", path.display());
                    return self.failed_with(path, &Error::new(Kind::Failed, text));
                }
                Err(errno) => Err(errno),
                Ok(folder) => {
                    let walked = sys::each_name(&folder, |child| {
                        path.push(sys::name_of(child));
                        self.delete_at(&folder, child, path, depth.saturating_add(1))?;
                        path.pop();
                        Ok(())
                    });
                    match walked {
                        Ok(()) => rustix::fs::unlinkat(parent, name, AtFlags::REMOVEDIR),
                        Err(Walk::Read(errno)) => Err(errno),
                        Err(Walk::Ended(Stop)) => return Err(Stop),
                    }
                }
            },
            Ok(_) => rustix::fs::unlinkat(parent, name, AtFlags::empty()),
        };
        match deleted {
            Ok(()) => {
                self.progress(1, path);
                Ok(())
            }
            Err(errno) => self.failed(path, "Can't delete", sys::error(errno)),
        }
    }
}

/// How deleting a move's original ended.
pub(crate) enum Removed {
    All,
    Stopped,
    NotAll(Error),
}

/// Why it ended early.
enum End {
    Stopped,
    Failed(Error),
}

impl From<Errno> for End {
    fn from(errno: Errno) -> Self {
        Self::Failed(sys::error(errno))
    }
}

/// Is what is now called `path` as it was when it was listed?
type Unchanged<'a> = &'a mut dyn FnMut(&Path, &Details) -> bool;
/// Called before each: `Err` stops.
type Step<'a> = &'a mut dyn FnMut(&Path) -> Flow;

/// The deletion of what a move copied.
pub(crate) struct Removal<'a> {
    unchanged: Unchanged<'a>,
    step: Step<'a>,
    kept: u32,
}

impl<'a> Removal<'a> {
    pub(crate) fn new(unchanged: Unchanged<'a>, step: Step<'a>) -> Self {
        Self { unchanged, step, kept: 0 }
    }

    /// Deletes `name` in `parent`, which was listed as `path`, and everything in it.
    pub(crate) fn all(mut self, parent: &OwnedFd, name: &OsStr, path: &Path) -> Removed {
        let done = c_name(name)
            .map_err(End::from)
            .and_then(|name| self.at(parent, &name, &mut path.to_owned(), 0));
        match (done, self.kept) {
            (Ok(()), 0) => Removed::All,
            (Ok(()), 1) => {
                Removed::NotAll(Error::new(Kind::Failed, "1 item changed after it was copied"))
            }
            (Ok(()), kept) => {
                let text = format!("{kept} items changed after they were copied");
                Removed::NotAll(Error::new(Kind::Failed, text))
            }
            (Err(End::Stopped), _) => Removed::Stopped,
            (Err(End::Failed(why)), _) => Removed::NotAll(why),
        }
    }

    fn at(
        &mut self,
        parent: &OwnedFd,
        name: &CStr,
        path: &mut PathBuf,
        depth: u32,
    ) -> Result<(), End> {
        (self.step)(path).map_err(|Stop| End::Stopped)?;
        if depth > DEPTH_MAX {
            return Err(End::Failed(too_deep()));
        }
        let now = match sys::state_at(parent, name) {
            Err(Errno::NOENT) => return Ok(()), // already gone
            now => now?,
        };
        if !(self.unchanged)(path, &now) {
            self.kept = self.kept.saturating_add(1);
            return Ok(());
        }
        if !now.is_folder() {
            return match rustix::fs::unlinkat(parent, name, AtFlags::empty()) {
                Err(Errno::NOENT) => Ok(()),
                gone => Ok(gone?),
            };
        }
        let folder = sys::open_folder_at(parent, name)?;
        let walked = sys::each_name(&folder, |child| {
            path.push(sys::name_of(child));
            self.at(&folder, child, path, depth.saturating_add(1))?;
            path.pop();
            Ok(())
        });
        match walked {
            Ok(()) => {}
            Err(Walk::Read(errno)) => return Err(errno.into()),
            Err(Walk::Ended(end)) => return Err(end),
        }
        match rustix::fs::unlinkat(parent, name, AtFlags::REMOVEDIR) {
            // Something in it was kept, and counted; or arrived since, and wasn't moved.
            Err(Errno::NOTEMPTY | Errno::EXIST) => Ok(()),
            gone => Ok(gone?),
        }
    }
}

/// Deletes `original` and everything in it, but only what `unchanged` vouches for. For a move from another
/// machine, on the one that holds the original.
///
/// # Errors
/// When anything was kept: it says how many.
pub fn remove_unchanged(original: &Reach, unchanged: Unchanged<'_>) -> Result<(), Error> {
    let (parent, name) = original.open_parent().map_err(sys::error)?;
    match Removal::new(unchanged, &mut |_| Ok(())).all(&parent, name, original.path()) {
        Removed::All => Ok(()),
        Removed::Stopped => Err(Error::cancelled()),
        Removed::NotAll(why) => Err(why),
    }
}
