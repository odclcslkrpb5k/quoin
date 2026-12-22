//! Putting something new where it belongs: under a hidden name first, then under its own, without
//! ever replacing what nobody agreed to replace.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::hash::{BuildHasher, RandomState};
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};

use rustix::fs::{AtFlags, CWD, Mode, OFlags, RenameFlags};
use rustix::io::Errno;

use crate::sys;

/// What the names of unfinished files start with. The tests look for leftovers by it.
const TEMP_PREFIX: &str = ".gbk-tmp-";
/// Names tried before giving up. They are random 64-bit numbers, so one is enough but for a miracle.
const TEMP_TRIES: u32 = 100;

/// A hidden name nobody will have by chance. It needn't be secret: what uses it makes it anew.
fn temp_name() -> OsString {
    // std seeds each `RandomState` from the system's random numbers.
    OsString::from(format!("{TEMP_PREFIX}{:016x}", RandomState::new().hash_one(0_u8)))
}

/// Something made under a hidden name. It is deleted unless it was put in its place, whatever
/// happens: an error, a cancelled copy, or a panic.
#[derive(Debug)]
pub(crate) struct Temp {
    path: PathBuf,
    placed: bool,
}

impl Temp {
    /// Has `create` make something in `folder`, under a name that is still free.
    pub(crate) fn new<T>(
        folder: &Path,
        mut create: impl FnMut(&Path) -> Result<T, Errno>,
    ) -> Result<(Self, T), Errno> {
        let mut tries = TEMP_TRIES;
        loop {
            let path = folder.join(temp_name());
            match create(&path) {
                Ok(made) => return Ok((Self { path, placed: false }, made)),
                Err(Errno::EXIST) if tries > 0 => tries = tries.saturating_sub(1),
                Err(errno) => return Err(errno),
            }
        }
    }

    /// An empty file that only its owner may read, until it has the permissions it should.
    pub(crate) fn file(folder: &Path) -> Result<(Self, File), Errno> {
        Self::new(folder, |path| {
            let flags =
                OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
            rustix::fs::open(path, flags, Mode::RUSR | Mode::WUSR).map(File::from)
        })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Gives it the name `to`: over what is there if `replace`, else only if nothing is.
    pub(crate) fn place(mut self, to: &Path, replace: bool, plain: bool) -> Result<(), Errno> {
        if replace {
            rustix::fs::rename(&self.path, to)?;
        } else {
            rename_new(CWD, self.path.as_os_str(), to.as_os_str(), false, plain)?;
        }
        self.placed = true;
        Ok(())
    }

    /// It has been given its name by other means.
    pub(crate) const fn placed(&mut self) {
        self.placed = true;
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        if !self.placed {
            // Nothing more can be done about one that can't be deleted.
            sys::may_fail(rustix::fs::unlink(&self.path));
        }
    }
}

/// Renames without ever replacing: `EXIST` if `to` is there. Both names are in, or start from, `dir`.
///
/// NFS and some others don't know `RENAME_NOREPLACE`. There the name is taken first, by an empty
/// file or folder of our own, which is then replaced. `plain`: act as if this were one of them.
pub(crate) fn rename_new(
    dir: impl AsFd,
    from: &OsStr,
    to: &OsStr,
    is_folder: bool,
    plain: bool,
) -> Result<(), Errno> {
    let dir = dir.as_fd();
    let renamed = if plain {
        Err(Errno::INVAL)
    } else {
        rustix::fs::renameat_with(dir, from, dir, to, RenameFlags::NOREPLACE)
    };
    if !matches!(renamed, Err(Errno::INVAL | Errno::NOSYS | Errno::OPNOTSUPP)) {
        return renamed;
    }
    if is_folder {
        rustix::fs::mkdirat(dir, to, Mode::RWXU)?;
    } else {
        let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW;
        rustix::fs::openat(dir, to, flags | OFlags::CLOEXEC, Mode::RUSR | Mode::WUSR)?;
    }
    rustix::fs::renameat(dir, from, dir, to).inspect_err(|_| {
        let flags = if is_folder { AtFlags::REMOVEDIR } else { AtFlags::empty() };
        sys::may_fail(rustix::fs::unlinkat(dir, to, flags));
    })
}

/// Is nothing called `name` in `folder`?
pub(crate) fn is_free(folder: &Path, name: &OsStr) -> bool {
    matches!(sys::state(&folder.join(name)), Err(Errno::NOENT))
}
