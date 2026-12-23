//! Moving: a rename where that is possible, else a copy, and only then a deletion.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::os::fd::OwnedFd;
use std::path::Path;

use base::Choice;
use rustix::fs::CWD;
use rustix::io::Errno;

use crate::DEPTH_MAX;
use crate::copy::{leads_to, rename_free};
use crate::remove::{Removal, Removed};
use crate::run::{Flow, Run, Stop, chosen_name};
use crate::sys::{self, Walk};

/// What is said when the copy was made but the original stays.
const KEPT: &str = "Copied, but kept the original of";

impl Run<'_> {
    /// Renames, over what is there if `replace`.
    fn rename(
        &self,
        from: &Path,
        to: &Path,
        of: &base::Details,
        replace: bool,
    ) -> Result<(), Errno> {
        let trial = &self.settings.trial;
        if trial.other_disk {
            Err(Errno::XDEV)
        } else if replace {
            rustix::fs::rename(from, to)
        } else {
            rename_free(from, to, of, trial.plain_rename)
        }
    }

    /// A move's copy must be on the disk before the original goes: otherwise a power cut right after
    /// loses the file in both places. One call covers the contents, the metadata and the folders of
    /// everything just copied. `target` was opened before the copy began, so an error that came
    /// while it was written counts. `false`: it failed, and the original stays.
    fn make_durable(&mut self, target: Result<OwnedFd, Errno>, folder: &Path) -> Flow<bool> {
        self.flushes = self.flushes.saturating_add(1);
        let flushed = if self.settings.trial.flush_fails {
            Err(Errno::IO)
        } else {
            target.and_then(rustix::fs::syncfs)
        };
        let Err(errno) = flushed else {
            return Ok(true);
        };
        let what = "The original was kept: the copy couldn't be saved to disk in";
        self.failed(folder, what, sys::error(errno)).map(|()| false)
    }

    /// Deletes the original of a finished copy: only what is as it was when it was listed.
    fn remove_copied(&mut self, from: &Path) -> Flow {
        let copied = self.copied.take().unwrap_or_default();
        let (folder, name) = sys::split(from);
        let parent = match sys::open_parent(folder) {
            Ok(parent) => parent,
            Err(errno) => return self.failed(from, KEPT, sys::error(errno)),
        };
        // What wasn't listed wasn't copied.
        let mut unchanged = |path: &Path, now: &base::Details| {
            copied.get(path).is_some_and(|listed| listed.is_unchanged(now))
        };
        let mut step = |path: &Path| {
            self.check()?;
            self.progress(0, path);
            Ok(())
        };
        let removal = Removal::new(&mut unchanged, &mut step);
        match removal.all(&parent, name, from) {
            Removed::All => Ok(()),
            Removed::Stopped => Err(Stop),
            Removed::NotAll(why) => self.failed(from, KEPT, why),
        }
    }

    /// To another disk: copies, and deletes the original only if the copy is complete and on the
    /// disk. This is the only way a move deletes anything here. `replace`: the user has agreed to
    /// replace the file of that name.
    fn move_by_copy(
        &mut self,
        from: &Path,
        folder: &Path,
        name: &OsStr,
        depth: u32,
        replace: bool,
    ) -> Flow<Option<OsString>> {
        let was_incomplete = std::mem::replace(&mut self.incomplete, false);
        let for_all = self.for_all;
        if replace {
            self.for_all = Some(Choice::Replace);
        }
        self.copied = Some(HashMap::new());
        let target = sys::open_parent(folder);
        let made = self.copy_into(from, folder, name, depth, None);
        if replace {
            self.for_all = for_all;
        }
        let made = made?;
        if !self.incomplete && self.make_durable(target, folder)? {
            self.remove_copied(from)?;
        }
        self.copied = None;
        self.incomplete |= was_incomplete;
        Ok(made)
    }

    /// Moves what is in a folder into another, and removes it if nothing stayed.
    fn merge(&mut self, from: &Path, to: &Path, depth: u32) -> Flow {
        let folder = match sys::open_folder_at(CWD, from) {
            Ok(folder) => folder,
            Err(errno) => return self.failed(from, "Can't read folder", sys::error(errno)),
        };
        let walked = sys::each_name(&folder, |name| {
            let name = sys::name_of(name);
            self.move_into(&from.join(name), to, name, depth.saturating_add(1)).map(|_made| ())
        });
        match walked {
            Ok(()) => {}
            Err(Walk::Ended(Stop)) => return Err(Stop),
            Err(Walk::Read(errno)) => {
                return self.failed(from, "Can't read folder", sys::error(errno));
            }
        }
        // It fails, and does no harm, when something was skipped.
        sys::may_fail(rustix::fs::rmdir(from));
        Ok(())
    }

    /// Moves `from` to `name` in `folder`, asking if that is taken. Gives the name it got, or `None`.
    pub(crate) fn move_into(
        &mut self,
        from: &Path,
        folder: &Path,
        name: &OsStr,
        depth: u32,
    ) -> Flow<Option<OsString>> {
        self.check()?;
        if depth > DEPTH_MAX {
            return self.too_deep(from).map(|()| None);
        }
        let of = match sys::state(from) {
            Ok(details) => details,
            Err(errno) => {
                return self.failed(from, "Can't move", sys::error(errno)).map(|()| None);
            }
        };
        let mut to = folder.join(name);
        let mut name = name.to_owned();
        let mut replace = false;
        if let Ok(there) = sys::state(&to) {
            if of.is_same_file(&there) {
                let (parent, was) = sys::split(from);
                let here = [parent, folder].map(sys::state);
                let is_there =
                    was == name && matches!(&here, [Ok(from), Ok(to)] if from.is_same_file(to));
                if is_there || of.is_folder() || of.nlink <= 1 {
                    return Ok(None);
                }
                // The system would say that all is well, and leave both.
                let text =
                    format!("\"{}\" is the same file already, by another name", to.display());
                let why = base::Error::new(base::Kind::Exists, text);
                return self.failed_with(&to, &why).map(|()| None);
            }
            let choice = self.ask(from, &to, there.is_folder())?;
            match choice {
                Choice::Skip | Choice::Cancel => {
                    self.incomplete = true;
                    return Ok(None);
                }
                Choice::Replace if of.is_folder() != there.is_folder() => {
                    return self.in_the_way(&to, of.is_folder()).map(|()| None);
                }
                Choice::Replace if of.is_folder() => {
                    return self.merge(from, &to, depth).map(|()| Some(name));
                }
                Choice::Replace if leads_to(from, &of, &there) => {
                    return self.is_its_link(&to).map(|()| None);
                }
                Choice::Replace => replace = true,
                Choice::KeepBoth => {
                    name = chosen_name(choice, folder, &name);
                    to = folder.join(&name);
                }
            }
        }

        let made = match self.rename(from, &to, &of, replace) {
            Ok(()) => {
                self.progress(of.bytes(), from);
                Some(name)
            }
            Err(Errno::XDEV) => self.move_by_copy(from, folder, &name, depth, replace)?,
            Err(errno) => {
                self.failed(from, "Can't move", sys::error(errno))?;
                None
            }
        };
        self.check()?;
        Ok(made)
    }

    /// From another machine: copies, makes the copy durable, and then has that machine delete the
    /// original, if the copy is complete.
    pub(crate) fn move_from(
        &mut self,
        from: &Path,
        folder: &Path,
        name: &OsStr,
    ) -> Flow<Option<OsString>> {
        let target = sys::open_parent(folder);
        let made = self.copy_into(from, folder, name, 0, None)?;
        if !self.incomplete
            && self.make_durable(target, folder)?
            && let Err(why) = self.source.remove(from)
        {
            self.check()?;
            self.failed(from, KEPT, why)?;
        }
        self.check()?;
        Ok(made)
    }
}
