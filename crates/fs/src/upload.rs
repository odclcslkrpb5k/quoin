//! Saving an edited file back where it came from, unless somebody changed that meanwhile.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::os::fd::{AsFd, OwnedFd};
use std::path::Path;

use base::{Choice, Details, Error, Kind, Token, Type};
use rustix::fs::{Mode, OFlags};
use rustix::io::Errno;

use crate::copy::{Broken, first_free, keep_attributes, keep_owner};
use crate::place::{Temp, rename_new};
use crate::run::{Hooks, Run, Settings};
use crate::source::Source;
use crate::sys;

/// How often the decision is taken again because the file changed meanwhile.
const ROUNDS: u32 = 3;
/// The permissions of a file that has none to take over.
const NEW_FILE: u32 = 0o644;

/// An edited file, and where it goes.
#[derive(Clone, Copy, Debug)]
pub struct Upload<'a> {
    /// The new contents, in the [`Source`].
    pub from: &'a Path,
    /// The file on this machine that they are for.
    pub target: &'a Path,
    /// That file as it was when it was opened for editing.
    pub base: Token,
}

/// What became of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    /// Its name in the target's folder.
    pub name: OsString,
    /// Its state: the base of the next upload.
    pub token: Token,
}

/// Why it isn't there.
enum Failure {
    Skipped,
    Cancelled,
    Failed(Error),
}

impl From<Errno> for Failure {
    fn from(errno: Errno) -> Self {
        Self::Failed(sys::error(errno))
    }
}

/// `name` in `folder`: `None` when nothing is there.
fn look(folder: &OwnedFd, name: &OsStr) -> Result<Option<Details>, Errno> {
    match sys::state_at(folder, name) {
        Ok(details) => Ok(Some(details)),
        Err(Errno::NOENT) => Ok(None),
        Err(errno) => Err(errno),
    }
}

/// Is `name` still what it was a moment ago, or still not there?
fn is_still(folder: &OwnedFd, name: &OsStr, was: Option<&Details>) -> bool {
    match (sys::state_at(folder, name), was) {
        (Ok(now), Some(was)) => now.is_same_file(was) && now.ctime_ns == was.ctime_ns,
        (Err(Errno::NOENT), None) => true,
        _ => false,
    }
}

/// Owner (where allowed), attributes and permissions of the old file, for the new one. Only the last
/// may not fail: being saved mustn't change who may read a file.
fn take_over(folder: &OwnedFd, name: &OsStr, old: &Details, out: &File) -> Result<(), Errno> {
    let ours = (rustix::process::getuid().as_raw(), rustix::process::getgid().as_raw());
    let mode = if (old.uid, old.gid) == ours { old.permissions() } else { keep_owner(out, old) };
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    if let Ok(file) = rustix::fs::openat(folder, name, flags, Mode::empty()) {
        keep_attributes(file.as_fd(), out.as_fd());
    }
    // After the owner, because changing that clears setuid.
    rustix::fs::fchmod(out, Mode::from_raw_mode(mode))
}

impl Run<'_> {
    /// The new contents, complete and on the disk, in a temporary file in `folder`.
    fn receive(&mut self, from: &Path, folder: &Path) -> Result<(Temp, File), Failure> {
        let mut file = self.source.open(from).map_err(Failure::Failed)?;
        let (temp, out) = Temp::file(folder)?;
        let (_, shown) = sys::split(from);
        self.pour(&mut *file, &out, Path::new(shown)).map_err(|why| match why {
            Broken::Stopped => Failure::Cancelled,
            Broken::Reading(why) | Broken::Writing(why) => Failure::Failed(why),
        })?;
        if file.state().is_none() {
            let text = "It changed while it was being sent; try again";
            return Err(Failure::Failed(Error::new(Kind::Failed, text)));
        }
        rustix::fs::fsync(&out)?;
        Ok((temp, out))
    }

    /// What to do about the target as it is now.
    fn decide(&mut self, upload: &Upload<'_>, now: Option<&Details>) -> Result<Choice, Failure> {
        // Gone: it is made again.
        let Some(now) = now else {
            return Ok(Choice::Replace);
        };
        if now.kind() != Type::File {
            let text = "It is no longer a file there";
            return Err(Failure::Failed(Error::new(Kind::NotRegularFile, text)));
        }
        let changed = !now.token().is_same(&upload.base);
        if !changed && now.nlink <= 1 {
            return Ok(Choice::Replace);
        }
        Ok(self.hooks.upload_conflict(upload.target, !changed))
    }

    fn upload(&mut self, upload: &Upload<'_>) -> Result<Written, Failure> {
        let size = self.source.details(upload.from).map_or(0, |details| details.size);
        self.expect(size);
        let (path, name) = sys::split(upload.target);
        let folder = sys::open_parent(path)?;
        let (mut temp, out) = self.receive(upload.from, path)?;
        let plain = self.settings.trial.plain_rename;
        // Decide on what is there; then, just before replacing it, make sure that it is still that.
        // Somebody's change in between is asked about again, never lost.
        for _ in 0..ROUNDS {
            let there = look(&folder, name)?;
            let choice = self.decide(upload, there.as_ref())?;
            if choice == Choice::Cancel || self.check().is_err() {
                return Err(Failure::Cancelled);
            }
            let there = there.filter(|_| choice != Choice::KeepBoth);
            let to = match choice {
                Choice::Skip => return Err(Failure::Skipped),
                Choice::KeepBoth => first_free(path, name),
                Choice::Replace | Choice::Cancel => name.to_owned(),
            };
            match &there {
                Some(old) => take_over(&folder, name, old, &out)?,
                None => rustix::fs::fchmod(&out, Mode::from_raw_mode(NEW_FILE))?,
            }
            if !is_still(&folder, &to, there.as_ref()) {
                continue;
            }
            // Of the same folder, in case it was moved since: only the name is `temp`'s.
            let (_, from) = sys::split(temp.path());
            let placed = if there.is_some() {
                rustix::fs::renameat(&folder, from, &folder, &to)
            } else {
                rename_new(&folder, from, &to, false, plain)
            };
            match placed {
                Err(Errno::EXIST) => continue,
                placed => placed?,
            }
            temp.placed();
            rustix::fs::fsync(&folder)?;
            let token = rustix::fs::fstat(&out).map(|st| sys::details_of(&st).token())?;
            return Ok(Written { name: to, token });
        }
        let text = "It keeps changing there; try again later";
        Err(Failure::Failed(Error::new(Kind::Busy, text)))
    }
}

/// Saves an edited file over the one it came from, if that is still as it was then. If it changed, or
/// has other names, [`Hooks::upload_conflict`] decides. If it is gone, it is made again. The new
/// file keeps the old one's permissions, attributes and, where allowed, owner. `None`: the user
/// chose not to.
///
/// # Errors
/// `Cancelled`, and whatever went wrong. The target is then as it was, or, if only making it durable
/// failed, already the new one: never half of either.
pub fn upload(
    source: &mut dyn Source,
    upload: &Upload<'_>,
    hooks: &mut dyn Hooks,
    settings: &Settings,
) -> Result<Option<Written>, Error> {
    match Run::new(source, hooks, settings).upload(upload) {
        Ok(written) => Ok(Some(written)),
        Err(Failure::Skipped) => Ok(None),
        Err(Failure::Cancelled) => Err(Error::cancelled()),
        Err(Failure::Failed(why)) => Err(why),
    }
}
