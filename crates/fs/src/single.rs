//! Operations on one file that need no progress: rename, create, permissions, details.

use std::ffi::{CString, OsStr, OsString};
use std::io::Write as _;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use base::{Details, Error, Info, Kind, check_name};
use rustix::fs::{AtFlags, CWD, FileType, Mode, OFlags, StatxFlags, StatxTimestamp};
use rustix::io::Errno;

use crate::copy::{first_free, rename_free};
use crate::place::Temp;
use crate::run::{Answer, Hooks};
use crate::sys;

/// The permissions to read, write and run.
const RWX: u32 = 0o777;
/// The permissions to read, and to run.
const READ: u32 = 0o444;
const RUN: u32 = 0o111;

fn about(errno: Errno, what: &str, path: &Path) -> Error {
    sys::error(errno).during(&format!("{what} \"{}\"", path.display()))
}

/// Renames in the same folder.
///
/// # Errors
/// `Exists`, rather than replace anything; and what the system says.
pub fn rename(path: &Path, name: &OsStr) -> Result<(), Error> {
    check_name(name)?;
    let (folder, _) = sys::split(path);
    let to = folder.join(name);
    if to == path {
        return Ok(());
    }
    let of = sys::state(path);
    let renamed = match &of {
        // The same file under another spelling, where a and A are one name: nothing is replaced.
        // A file with several names may have this one too, and then a rename would do nothing.
        Ok(of)
            if (of.is_folder() || of.nlink <= 1)
                && sys::state(&to).is_ok_and(|there| there.is_same_file(of)) =>
        {
            rustix::fs::rename(path, &to)
        }
        Ok(of) => rename_free(path, &to, of, false),
        Err(errno) => Err(*errno),
    };
    renamed.map_err(|errno| match errno {
        Errno::EXIST => already_exists(name),
        errno => about(errno, "Can't rename to", Path::new(name)),
    })
}

fn already_exists(name: &OsStr) -> Error {
    Error::new(Kind::Exists, format!("\"{}\" already exists", name.display()))
}

/// What to create.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewItem {
    File,
    Folder,
}

/// Creates an empty file or folder, with the permissions that the umask leaves.
///
/// # Errors
/// `Exists`, rather than replace anything; and what the system says.
pub fn create(folder: &Path, name: &OsStr, what: NewItem) -> Result<(), Error> {
    check_name(name)?;
    let parent = sys::open_parent(folder).map_err(|errno| about(errno, "Can't open", folder))?;
    let mode = |bits| Mode::from_raw_mode(bits);
    let created = match what {
        NewItem::Folder => rustix::fs::mkdirat(&parent, name, mode(0o777)),
        NewItem::File => {
            let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW;
            rustix::fs::openat(&parent, name, flags | OFlags::CLOEXEC, mode(0o666)).map(drop)
        }
    };
    created.map_err(|errno| match errno {
        Errno::EXIST => already_exists(name),
        errno => about(errno, "Can't create", Path::new(name)),
    })
}

/// A name like `name` that is free in `folder`: "name (1).ext" or later.
#[must_use]
pub fn free_name(folder: &Path, name: &OsStr) -> OsString {
    first_free(folder, name)
}

/// Gives what `path` is, or leads to, the permissions that `make` makes of its present ones.
fn change_mode(path: &Path, make: impl Fn(&Details) -> Result<u32, Error>) -> Result<(), Error> {
    let of = rustix::fs::stat(path).map(|st| sys::details_of(&st));
    let of = of.map_err(|errno| about(errno, "Can't read", path))?;
    let mode = make(&of)?;
    if mode == of.permissions() {
        return Ok(());
    }
    let changed = rustix::fs::chmod(path, Mode::from_raw_mode(mode));
    changed.map_err(|errno| about(errno, "Can't change permissions of", path))
}

/// Lets everybody run it who may read it, or nobody.
///
/// # Errors
/// `NotRegularFile` for a folder and the like; and what the system says.
pub fn set_executable(path: &Path, executable: bool) -> Result<(), Error> {
    change_mode(path, |of| {
        if of.kind() != base::Type::File {
            let text = format!("\"{}\" is not a regular file", path.display());
            return Err(Error::new(Kind::NotRegularFile, text));
        }
        let old = of.permissions();
        Ok(if executable { old | ((old & READ) >> 2) } else { old & !RUN })
    })
}

/// The same for each. One that fails is asked about when there are several, and is the error when
/// there is only one.
///
/// # Errors
/// That one's, or `Cancelled`.
pub fn set_executable_each(
    paths: &[PathBuf],
    executable: bool,
    hooks: &mut dyn Hooks,
) -> Result<(), Error> {
    for path in paths {
        if hooks.is_cancelled() {
            return Err(Error::cancelled());
        }
        match set_executable(path, executable) {
            Err(why) if paths.len() == 1 => return Err(why),
            Err(why) if hooks.error(path, &why) == Answer::Cancel => {
                return Err(Error::cancelled());
            }
            Ok(()) | Err(_) => {}
        }
    }
    Ok(())
}

/// Sets who may read, write and run it. Setuid, setgid and sticky stay.
///
/// # Errors
/// What the system says.
pub fn set_permissions(path: &Path, rwx: u32) -> Result<(), Error> {
    change_mode(path, |of| Ok((of.permissions() & !RWX) | (rwx & RWX)))
}

/// What Properties shows, but for the names of the owner and the group, and git's part.
///
/// # Errors
/// What the system says.
pub fn info(path: &Path) -> Result<Info, Error> {
    let want = StatxFlags::BASIC_STATS | StatxFlags::BTIME;
    let ask = |flags| rustix::fs::statx(CWD, path, AtFlags::NO_AUTOMOUNT | flags, want);
    let mut st =
        ask(AtFlags::SYMLINK_NOFOLLOW).map_err(|errno| about(errno, "Can't read", path))?;
    let (mut link, mut dangling) = (None, false);
    if FileType::from_raw_mode(u32::from(st.stx_mode)) == FileType::Symlink {
        let target = rustix::fs::readlink(path, Vec::new());
        link = Some(OsString::from_vec(target.map(CString::into_bytes).unwrap_or_default()));
        match ask(AtFlags::empty()) {
            Ok(target) => st = target,
            Err(_) => dangling = true,
        }
    }
    let ns = |time: StatxTimestamp| sys::to_ns(time.tv_sec, u64::from(time.tv_nsec));
    let has_btime = StatxFlags::from_bits_retain(st.stx_mask).contains(StatxFlags::BTIME);
    Ok(Info {
        link,
        dangling,
        mode: u32::from(st.stx_mode),
        size: st.stx_size,
        uid: st.stx_uid,
        gid: st.stx_gid,
        atime_ns: ns(st.stx_atime),
        mtime_ns: ns(st.stx_mtime),
        ctime_ns: ns(st.stx_ctime),
        btime_ns: has_btime.then(|| ns(st.stx_btime)),
        ..Info::default()
    })
}

/// Writes a small file of Quoin's own: whole or not at all, even if the machine stops, and for nobody
/// else to read.
///
/// # Errors
/// What the system says. Then the old one is still there.
pub fn write_whole(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    let (folder, _) = sys::split(path);
    let write = || {
        let (temp, mut file) = Temp::file(folder)?;
        file.write_all(bytes).map_err(|why| Errno::from_io_error(&why).unwrap_or(Errno::IO))?;
        rustix::fs::fsync(&file)?;
        temp.place(path, true, false)?;
        // The new name, too. Not every file system can.
        sys::may_fail(sys::open_parent(folder).and_then(|folder| rustix::fs::fsync(&folder)));
        Ok(())
    };
    write().map_err(|errno| about(errno, "Can't write", path))
}
