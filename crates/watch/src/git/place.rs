//! Finding the work tree that a folder is in.

use std::ffi::OsStr;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

use rustix::fs::{CWD, FileType, Mode, OFlags};

/// The longest `.git` file, which is one path.
const GIT_FILE_MAX: u64 = 4096;

/// A work tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub top: PathBuf,
    /// Where git keeps what it knows: mostly `top/.git`.
    pub git_folder: PathBuf,
}

/// Filesystems that git isn't run on (linux/magic.h): of other machines, of programs (FUSE), and those
/// of things that are plugged in.
const REFUSED: [u32; 18] = [
    0x6969,      // NFS
    0x517B,      // SMB
    0xFF53_4D42, // CIFS
    0xFE53_4D42, // SMB2
    0x6573_5546, // FUSE: sshfs, ntfs-3g
    0x0102_1997, // 9P
    0x5346_414F, // AFS
    0x00C3_6400, // Ceph
    0x7375_7245, // Coda
    0x564C,      // NCP
    0x4D44,      // FAT
    0x2011_BAB0, // exFAT
    0x5346_544E, // NTFS, the old driver
    0x7366_746E, // NTFS, ntfs3
    0x9660,      // ISO 9660
    0x1501_3346, // UDF
    0x4244,      // HFS
    0x482B,      // HFS+
];

/// Is `path`, on a filesystem of this kind, one that git isn't run on?
#[must_use]
pub fn is_refused(magic: u32, path: &Path) -> bool {
    REFUSED.contains(&magic) || path.starts_with("/media") || path.starts_with("/run/media")
}

/// A folder of the user's own, on a disk of this machine?
fn is_trusted(folder: &Path) -> bool {
    let Ok(st) = rustix::fs::stat(folder) else { return false };
    let Ok(fs) = rustix::fs::statfs(folder) else { return false };
    let magic = u32::try_from(fs.f_type & 0xFFFF_FFFF).unwrap_or_default();
    FileType::from_raw_mode(st.st_mode) == FileType::Directory
        && st.st_uid == rustix::process::geteuid().as_raw()
        && !is_refused(magic, folder)
}

/// `path` from `base`, without `.` and `..`, which are taken by their names alone, as git does.
pub(super) fn clean(base: &Path, path: &Path) -> PathBuf {
    let mut whole = PathBuf::new();
    for part in base.join(path).components() {
        match part {
            Component::ParentDir => {
                whole.pop();
            }
            Component::CurDir => {}
            Component::RootDir | Component::Normal(_) | Component::Prefix(_) => whole.push(part),
        }
    }
    whole
}

/// What a `.git` file says, in a linked work tree or a submodule: `gitdir: PATH`.
fn read_git_file(folder: &Path, file: &Path) -> Option<PathBuf> {
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let file = rustix::fs::openat(CWD, file, flags, Mode::empty()).ok()?;
    let mode = rustix::fs::fstat(&file).ok()?.st_mode;
    if FileType::from_raw_mode(mode) != FileType::RegularFile {
        return None;
    }
    let mut text = Vec::new();
    let most = GIT_FILE_MAX.saturating_add(1);
    std::fs::File::from(file).take(most).read_to_end(&mut text).ok()?;
    if u64::try_from(text.len()).ok()? > GIT_FILE_MAX || text.contains(&0) {
        return None;
    }
    let path = text.strip_prefix(b"gitdir: ")?.trim_ascii_end();
    (!path.is_empty()).then(|| clean(folder, Path::new(OsStr::from_bytes(path))))
}

/// The work tree that `folder` is in, by its whole path. `None` when it is in none, in git's own
/// folder, or in one that git isn't run in. Looks no further than the edge of the filesystem, like git.
#[must_use]
pub fn find(folder: &Path) -> Option<Place> {
    let is_gits_own = folder.components().any(|part| part.as_os_str() == ".git");
    if !folder.is_absolute() || is_gits_own {
        return None;
    }
    let dev = rustix::fs::stat(folder).ok()?.st_dev;
    let start = clean(Path::new("/"), folder);
    for top in start.ancestors() {
        if rustix::fs::stat(top).ok()?.st_dev != dev {
            return None;
        }
        let git = top.join(".git");
        let Ok(st) = rustix::fs::lstat(&git) else { continue };
        let is_folder = FileType::from_raw_mode(st.st_mode) == FileType::Directory;
        let git_folder = if is_folder { git } else { read_git_file(top, &git)? };
        let is_ours = is_trusted(top) && is_trusted(&git_folder);
        return is_ours.then(|| Place { top: top.to_owned(), git_folder });
    }
    None
}
