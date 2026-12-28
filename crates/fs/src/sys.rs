//! The system's answers in our own words.

use std::ffi::{CStr, OsStr, OsString};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::Path;

use base::{Details, Error, Type};
use rustix::fs::{AtFlags, CWD, Mode, OFlags, RawDir, ResolveFlags, Stat, Timespec, Timestamps};
use rustix::io::Errno;
use rustix::path::Arg;

/// Nanoseconds in a second.
const NS_PER_S: i64 = 1_000_000_000;
/// Bytes of a folder's listing read at a time, as glibc does.
const LISTING_CHUNK: usize = 32 << 10;

/// For what is tried because it is better, and whose failure changes nothing: an owner that can't be
/// kept, a leftover that can't be deleted. Everything else is reported.
pub(crate) const fn may_fail(_: Result<(), Errno>) {}

pub(crate) fn error(errno: Errno) -> Error {
    Error::from_errno(errno.raw_os_error())
}

/// Of an error of std, which has an errno whenever the system refused something.
pub(crate) fn io_error(error: &std::io::Error) -> Error {
    match error.raw_os_error() {
        Some(errno) => Error::from_errno(errno),
        None => Error::new(base::Kind::Failed, error.to_string()),
    }
}

/// Nanoseconds since 1970; a time too far away for that is the nearest there is.
pub(crate) fn to_ns(seconds: i64, ns: u64) -> i64 {
    let ns = i64::try_from(ns).unwrap_or(0);
    let all = seconds.checked_mul(NS_PER_S).and_then(|all| all.checked_add(ns));
    all.unwrap_or(if seconds < 0 { i64::MIN } else { i64::MAX })
}

/// The part under a second is never negative: before 1970, the second is the one before.
const fn timespec(ns: i64) -> Timespec {
    Timespec { tv_sec: ns.div_euclid(NS_PER_S), tv_nsec: ns.rem_euclid(NS_PER_S) }
}

/// The access and modification times, to be given to a copy.
pub(crate) const fn times(of: &Details) -> Timestamps {
    Timestamps { last_access: timespec(of.atime_ns), last_modification: timespec(of.mtime_ns) }
}

/// Without what a link says.
pub(crate) fn details_of(st: &Stat) -> Details {
    Details {
        mode: st.st_mode,
        uid: st.st_uid,
        gid: st.st_gid,
        nlink: st.st_nlink,
        size: u64::try_from(st.st_size).unwrap_or(0),
        dev: st.st_dev,
        ino: st.st_ino,
        rdev: st.st_rdev,
        atime_ns: to_ns(st.st_atime, st.st_atime_nsec),
        mtime_ns: to_ns(st.st_mtime, st.st_mtime_nsec),
        ctime_ns: to_ns(st.st_ctime, st.st_ctime_nsec),
        target: None,
    }
}

/// `name` in folder `dir`, a link not followed, and without what it says.
pub(crate) fn state_at(dir: impl AsFd, name: impl Arg) -> Result<Details, Errno> {
    rustix::fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW).map(|st| details_of(&st))
}

pub(crate) fn state(path: &Path) -> Result<Details, Errno> {
    state_at(CWD, path)
}

/// `name` in folder `dir`, a link not followed, with what a link says.
pub(crate) fn details_at<P: Arg + Copy>(dir: impl AsFd, name: P) -> Result<Details, Errno> {
    let mut details = state_at(dir.as_fd(), name)?;
    if details.kind() == Type::Link {
        let target = rustix::fs::readlinkat(dir, name, Vec::new())?;
        details.target = Some(OsString::from_vec(target.into_bytes()));
    }
    Ok(details)
}

/// The details of what is open, which may be a link itself.
pub(crate) fn details_of_open(file: &OwnedFd) -> Result<Details, Errno> {
    let mut details = details_of(&rustix::fs::fstat(file)?);
    if details.kind() == Type::Link {
        let target = rustix::fs::readlinkat(file, "", Vec::new())?;
        details.target = Some(OsString::from_vec(target.into_bytes()));
    }
    Ok(details)
}

/// A file's details, a link not followed.
///
/// # Errors
/// What the system says.
pub fn details(path: &Path) -> Result<Details, Error> {
    details_at(CWD, path).map_err(error)
}

/// Opens a folder to walk it. Never through a link.
pub(crate) fn open_folder_at(dir: impl AsFd, name: impl Arg) -> Result<OwnedFd, Errno> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    rustix::fs::openat(dir, name, flags, Mode::empty())
}

/// The same, but not if something is mounted there: that is another disk, or a part of one that is
/// somewhere else too, and `EXDEV` then.
pub(crate) fn open_same_disk(dir: impl AsFd, name: impl Arg) -> Result<OwnedFd, Errno> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let limits = ResolveFlags::NO_XDEV | ResolveFlags::NO_SYMLINKS;
    rustix::fs::openat2(dir, name, flags, Mode::empty(), limits)
}

/// Opens the folder that something is in, or goes into. The way there may lead through links.
pub(crate) fn open_parent(path: &Path) -> Result<OwnedFd, Errno> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    rustix::fs::open(path, flags, Mode::empty())
}

/// Why walking a folder ended early.
pub(crate) enum Walk<E> {
    /// It couldn't be read to its end.
    Read(Errno),
    /// What was called for an entry wanted no more.
    Ended(E),
}

/// Calls `each` with the name of everything in an open folder.
pub(crate) fn each_name<E>(
    folder: &OwnedFd,
    mut each: impl FnMut(&CStr) -> Result<(), E>,
) -> Result<(), Walk<E>> {
    let mut chunk = Vec::with_capacity(LISTING_CHUNK);
    let mut entries = RawDir::new(folder, chunk.spare_capacity_mut());
    while let Some(entry) = entries.next() {
        match entry {
            Ok(entry) if matches!(entry.file_name().to_bytes(), b"." | b"..") => {}
            Ok(entry) => each(entry.file_name()).map_err(Walk::Ended)?,
            Err(Errno::INTR) => {}
            Err(errno) => return Err(Walk::Read(errno)),
        }
    }
    Ok(())
}

pub(crate) fn name_of(name: &CStr) -> &OsStr {
    OsStr::from_bytes(name.to_bytes())
}

/// The folder that `path` is in, and its name there. The root is in itself, as `dirname` has it.
pub(crate) fn split(path: &Path) -> (&Path, &OsStr) {
    let folder = match path.parent() {
        Some(parent) if parent.as_os_str().is_empty() => Path::new("."),
        Some(parent) => parent,
        None => Path::new("/"),
    };
    (folder, path.file_name().unwrap_or(path.as_os_str()))
}

#[cfg(test)]
mod tests {
    use rustix::io::{FdFlags, fcntl_getfd};

    use super::*;
    use crate::reach::{Reach, Root};

    /// A link may take a folder's place between the look at it and the opening.
    #[test]
    fn no_folder_is_opened_through_a_link() {
        let root = std::env::temp_dir().join(format!("quoin-links-{}", std::process::id()));
        std::fs::create_dir_all(root.join("folder/inner")).expect("folders");
        std::fs::write(root.join("folder/file"), "").expect("a file");
        std::os::unix::fs::symlink("folder", root.join("link")).expect("a link");
        std::os::unix::fs::symlink("file", root.join("folder/other")).expect("a link");
        let root = std::fs::canonicalize(&root).expect("a path without links");
        let dir = open_parent(&root).expect("it is there");
        let is_closed_by_exec = |file: &OwnedFd| fcntl_getfd(file) == Ok(FdFlags::CLOEXEC);
        assert!(is_closed_by_exec(&dir));
        let both = |name: &str| [open_folder_at(&dir, name), open_same_disk(&dir, name)];
        for folder in both("folder") {
            assert!(is_closed_by_exec(&folder.expect("a folder")));
        }
        assert!(both("link").iter().all(Result::is_err));
        assert!(both("folder/file").iter().all(Result::is_err), "it isn't a folder");
        assert!(open_parent(&root.join("link")).is_ok(), "the way there may be one");
        assert!(open_parent(&root.join("folder/file")).is_err());

        // The same for what the other side names, with a limit to where it leads and without.
        let allowed = Root::new(&root).expect("a tidy path");
        let allowed = |path: &Path| allowed.reach(path).expect("inside");
        let both = |name: &str| {
            let path = root.join(name);
            [Reach::anywhere(&path), allowed(&path)]
        };
        assert!(both("folder").iter().all(|reach| reach.open_folder().is_ok()));
        assert!(both("link").iter().all(|reach| reach.open_folder().is_err()));
        assert!(both("folder/file").iter().all(|reach| reach.open_folder().is_err()));
        assert!(both("folder/file").iter().all(|reach| reach.open().is_ok()));
        assert!(both("folder/other").iter().all(|reach| reach.open().is_err()));
        assert!(allowed(&root.join("folder/file")).open_parent().is_ok());
        assert!(allowed(&root.join("link/file")).open_parent().is_err());
        assert!(allowed(&root.join("folder/file/x")).open_parent().is_err());
        assert!(allowed(&root.join("link/file")).open().is_err());
        std::fs::remove_dir_all(&root).expect("cleaned up");
    }
}
