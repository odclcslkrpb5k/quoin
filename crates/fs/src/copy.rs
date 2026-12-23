//! Copying, with everything that belongs to a file.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::Write;
use std::os::fd::{AsFd, BorrowedFd};
use std::path::Path;

use base::{Choice, Details, Error, Kind, Type};
use rustix::fs::{AtFlags, CWD, FileType, Gid, Mode, Uid, XattrFlags};
use rustix::io::Errno;

use crate::place::{Temp, is_free, rename_new};
use crate::run::{Flow, Run, Stop, chosen_name, inside_itself};
use crate::source::SourceFile;
use crate::{DEPTH_MAX, sys};

/// Bytes the kernel copies in one go, between two reports of progress.
const COPY_CHUNK: usize = 4 << 20;
/// Bytes read and written in one go where the kernel can't copy by itself.
const BUFFER: usize = 1 << 20;
/// The permissions that mean the same on every machine: not setuid, setgid and sticky.
const PORTABLE_BITS: u32 = 0o777;

/// The permissions that run a program as its owner, or as its group.
const AS_ANOTHER: u32 = 0o6000;

/// Filesystems on the network, by their number in `statfs`: AFS, NFS, SMB (two), Ceph and 9P. They may
/// report a failed write only when the file is closed, and Rust has no way to hear that.
const NETWORK: [i64; 6] = [0x5346_414F, 0x6969, 0xFF53_4D42, 0xFE53_4D42, 0x00C3_6400, 0x0102_1997];
/// FUSE's number: sshfs and others on the network, but also disks (NTFS).
const FUSE: i64 = 0x6573_5546;

/// Why the contents didn't arrive.
pub(crate) enum Broken {
    Stopped,
    Reading(Error),
    Writing(Error),
}

fn writing(errno: Errno) -> Broken {
    Broken::Writing(sys::error(errno))
}

/// Would a write that failed be told only at the end? Disks have a device number of their own.
fn tells_late(filesystem: i64, dev: u64) -> bool {
    NETWORK.contains(&filesystem) || (filesystem == FUSE && rustix::fs::major(dev) == 0)
}

/// Makes sure that everything written to `out` arrived, where it could fail unnoticed.
pub(crate) fn settle(out: &File) -> Result<(), Errno> {
    let filesystem = rustix::fs::fstatfs(out)?.f_type;
    let dev = rustix::fs::fstat(out)?.st_dev;
    if tells_late(filesystem, dev) { rustix::fs::fsync(out) } else { Ok(()) }
}

/// Owner and group; if that isn't allowed, the group alone; if that isn't either, nothing. Gives the
/// permissions that are right then: a program that runs as its owner mustn't run as another one.
pub(crate) fn keep_owner(out: impl AsFd, of: &Details) -> u32 {
    keep_owner_by(of, |uid, gid| rustix::fs::fchown(&out, uid, Some(gid)))
}

/// The same by path.
fn keep_owner_at(path: &Path, of: &Details) -> u32 {
    keep_owner_by(of, |uid, gid| {
        rustix::fs::chownat(CWD, path, uid, Some(gid), AtFlags::SYMLINK_NOFOLLOW)
    })
}

fn keep_owner_by(of: &Details, chown: impl Fn(Option<Uid>, Gid) -> Result<(), Errno>) -> u32 {
    let (uid, gid) = (Uid::from_raw(of.uid), Gid::from_raw(of.gid));
    if chown(Some(uid), gid).is_ok() {
        of.permissions()
    } else {
        sys::may_fail(chown(None, gid));
        of.permissions() & !AS_ANOTHER
    }
}

/// Reads what is `size` long. `None` when there is none, or it has changed meanwhile.
fn sized(
    size: Result<usize, Errno>,
    read: impl FnOnce(&mut [u8]) -> Result<usize, Errno>,
) -> Option<Vec<u8>> {
    let mut bytes = vec![0; size.ok()?];
    // Asked for nothing, the system gives the size instead.
    if !bytes.is_empty() {
        let length = read(&mut bytes).ok()?;
        bytes.truncate(length);
    }
    Some(bytes)
}

/// The names in a list of extended attributes: each ends with a zero.
fn attribute_names(list: &[u8]) -> impl Iterator<Item = &[u8]> {
    list.split(|&byte| byte == 0).filter(|name| !name.is_empty())
}

/// Every extended attribute (the user's, ACLs, ...) that the new file accepts.
pub(crate) fn keep_attributes(from: BorrowedFd<'_>, to: BorrowedFd<'_>) {
    let list = sized(rustix::fs::flistxattr_query(from), |buf| rustix::fs::flistxattr(from, buf))
        .unwrap_or_default();
    for name in attribute_names(&list) {
        if let Some(value) = sized(rustix::fs::fgetxattr_query(from, name), |buf| {
            rustix::fs::fgetxattr(from, name, buf)
        }) {
            sys::may_fail(rustix::fs::fsetxattr(to, name, &value, XattrFlags::empty()));
        }
    }
}

/// The same by path, not following a link.
fn keep_attributes_at(from: &Path, to: &Path) {
    let list = sized(rustix::fs::llistxattr_query(from), |buf| rustix::fs::llistxattr(from, buf))
        .unwrap_or_default();
    for name in attribute_names(&list) {
        if let Some(value) = sized(rustix::fs::lgetxattr_query(from, name), |buf| {
            rustix::fs::lgetxattr(from, name, buf)
        }) {
            sys::may_fail(rustix::fs::lsetxattr(to, name, &value, XattrFlags::empty()));
        }
    }
}

impl Run<'_> {
    /// Owner, attributes, permissions and times of a folder, link or special file. The permissions
    /// come after the owner, because changing that clears setuid and setgid.
    fn keep_metadata(&self, from: &Path, to: &Path, of: &Details) {
        let mut mode = of.permissions() & PORTABLE_BITS;
        if self.source.is_local() {
            mode = keep_owner_at(to, of);
            keep_attributes_at(from, to);
        }
        // A link has no permissions of its own.
        if of.kind() != Type::Link {
            sys::may_fail(rustix::fs::chmodat(
                CWD,
                to,
                Mode::from_raw_mode(mode),
                AtFlags::empty(),
            ));
        }
        sys::may_fail(rustix::fs::utimensat(CWD, to, &sys::times(of), AtFlags::SYMLINK_NOFOLLOW));
    }

    /// Copies the contents of `file` to `out`.
    pub(crate) fn pour(
        &mut self,
        file: &mut dyn SourceFile,
        out: &File,
        shown: &Path,
    ) -> Result<(), Broken> {
        // Where both are on filesystems that can, the kernel copies, or shares the contents.
        let mut copied = false;
        while let Some(fd) = file.fd() {
            self.check().map_err(|Stop| Broken::Stopped)?;
            match rustix::fs::copy_file_range(fd, None, out, None, COPY_CHUNK) {
                // Nothing at all may also mean that the file's size isn't known: reading tells.
                Ok(0) if !copied => break,
                Ok(0) => return Ok(()),
                Ok(more) => {
                    copied = true;
                    self.progress(u64::try_from(more).unwrap_or(0), shown);
                }
                Err(Errno::INTR) => {}
                Err(Errno::XDEV | Errno::INVAL | Errno::NOSYS | Errno::OPNOTSUPP | Errno::BADF) => {
                    break;
                }
                Err(errno) => return Err(writing(errno)),
            }
        }
        let mut buffer = std::mem::take(&mut self.buffer);
        buffer.resize(BUFFER, 0);
        let poured = self.pour_through(&mut buffer, file, out, shown);
        self.buffer = buffer;
        poured
    }

    fn pour_through(
        &mut self,
        buffer: &mut [u8],
        file: &mut dyn SourceFile,
        mut out: &File,
        shown: &Path,
    ) -> Result<(), Broken> {
        loop {
            self.check().map_err(|Stop| Broken::Stopped)?;
            let read = match file.read(buffer) {
                Ok(read) => read,
                // Another machine's wait ends in an error when the user cancels.
                Err(_) if self.check().is_err() => return Err(Broken::Stopped),
                Err(why) => return Err(Broken::Reading(why)),
            };
            let Some(bytes) = buffer.get(..read).filter(|bytes| !bytes.is_empty()) else {
                return Ok(());
            };
            out.write_all(bytes).map_err(|why| Broken::Writing(sys::io_error(&why)))?;
            self.progress(u64::try_from(read).unwrap_or(0), shown);
        }
    }

    /// Everything of a file but its name.
    fn fill(
        &mut self,
        file: &mut dyn SourceFile,
        out: &File,
        from: &Path,
        of: &Details,
        replace: bool,
    ) -> Result<(), Broken> {
        self.pour(file, out, from)?;
        let mut mode = of.permissions() & PORTABLE_BITS;
        if self.source.is_local() {
            mode = keep_owner(out, of);
            if let Some(fd) = file.fd() {
                keep_attributes(fd, out.as_fd());
            }
        }
        rustix::fs::fchmod(out, Mode::from_raw_mode(mode)).map_err(writing)?;
        rustix::fs::futimens(out, &sys::times(of)).map_err(writing)?;
        // The new contents must be on the disk before the old ones go.
        if replace { rustix::fs::fsync(out) } else { settle(out) }.map_err(writing)
    }

    /// Copies a file by way of a temporary one beside `to`. `false`: it failed, and was skipped.
    fn copy_file(&mut self, from: &Path, to: &Path, of: &Details, replace: bool) -> Flow<bool> {
        let mut file = match self.source.open(from) {
            Ok(file) => file,
            Err(why) => return self.failed(from, "Can't read", why).map(|()| false),
        };
        let (folder, _) = sys::split(to);
        let (temp, out) = match Temp::file(folder) {
            Ok(made) => made,
            Err(errno) => {
                return self.failed(to, "Can't create", sys::error(errno)).map(|()| false);
            }
        };
        let filled = self.fill(&mut *file, &out, from, of, replace);
        let plain = self.settings.trial.plain_rename;
        match filled.and_then(|()| temp.place(to, replace, plain).map_err(writing)) {
            Ok(()) => Ok(true),
            Err(Broken::Stopped) => Err(Stop),
            Err(Broken::Reading(why)) => self.failed(from, "Can't read", why).map(|()| false),
            Err(Broken::Writing(why)) => self.failed(to, "Can't write", why).map(|()| false),
        }
    }

    /// Makes a link, pipe, socket or device with `create`: at `to` itself, or beside it to replace it.
    fn copy_node(
        &mut self,
        from: &Path,
        to: &Path,
        of: &Details,
        replace: bool,
        create: impl Fn(&Path) -> Result<(), Errno>,
    ) -> Flow<bool> {
        let (folder, _) = sys::split(to);
        let made = if replace {
            Temp::new(folder, &create).and_then(|(temp, ())| {
                self.keep_metadata(from, temp.path(), of);
                temp.place(to, true, false)
            })
        } else {
            create(to).map(|()| self.keep_metadata(from, to, of))
        };
        match made {
            Ok(()) => Ok(true),
            Err(errno) => self.failed(to, "Can't create", sys::error(errno)).map(|()| false),
        }
    }

    /// Copies what is in a folder. `merge`: `to` is there already, and keeps its own metadata.
    fn copy_folder(
        &mut self,
        from: &Path,
        to: &Path,
        of: &Details,
        merge: bool,
        depth: u32,
    ) -> Flow<bool> {
        // Where one disk is seen in two places, the text of the paths doesn't tell.
        if self.source.is_local() && self.made.contains(&(of.dev, of.ino)) {
            return self.failed_with(from, &inside_itself(from)).map(|()| false);
        }
        let items = match self.source.list(from) {
            Ok(items) => items,
            Err(why) => return self.failed(from, "Can't read folder", why).map(|()| false),
        };
        if !merge {
            // For its owner alone while it is being filled.
            let made = rustix::fs::mkdir(to, Mode::RWXU).and_then(|()| sys::state(to));
            match made {
                Ok(made) => self.made.insert((made.dev, made.ino)),
                Err(errno) => {
                    let why = sys::error(errno);
                    return self.failed(to, "Can't create folder", why).map(|()| false);
                }
            };
        }
        for item in items {
            let path = from.join(&item.name);
            self.copy_into(&path, to, &item.name, depth.saturating_add(1), item.details)?;
        }
        if !merge {
            // Last, because filling it changed its times.
            self.keep_metadata(from, to, of);
        }
        Ok(true)
    }

    /// Copies `from` to `name` in `folder`, asking if that is taken. Gives the name it got, or `None`
    /// if it was skipped. `known`: its details from the listing it was found in.
    pub(crate) fn copy_into(
        &mut self,
        from: &Path,
        folder: &Path,
        name: &OsStr,
        depth: u32,
        known: Option<Details>,
    ) -> Flow<Option<OsString>> {
        self.check()?;
        if depth > DEPTH_MAX {
            return self.too_deep(from).map(|()| None);
        }
        let of = match known.map_or_else(|| self.source.details(from), Ok) {
            Ok(details) => details,
            Err(why) => return self.failed(from, "Can't read", why).map(|()| None),
        };
        if let Some(copied) = &mut self.copied {
            // As it is before it is read: whatever changes from here on keeps the original.
            copied.insert(from.to_owned(), of.listed());
        }

        let mut to = folder.join(name);
        let mut name = name.to_owned();
        let mut replace = false;
        if let Ok(there) = sys::state(&to) {
            let is_itself = self.source.is_local() && of.is_same_file(&there);
            // Pasted where it came from, it is a second one.
            let choice =
                if is_itself { Choice::KeepBoth } else { self.ask(from, &to, there.is_folder())? };
            match choice {
                Choice::Skip | Choice::Cancel => {
                    self.incomplete = true;
                    return Ok(None);
                }
                Choice::Replace if of.is_folder() != there.is_folder() => {
                    return self.in_the_way(&to, of.is_folder()).map(|()| None);
                }
                Choice::Replace if self.source.is_local() && leads_to(from, &of, &there) => {
                    return self.is_its_link(&to).map(|()| None);
                }
                Choice::Replace => replace = true,
                Choice::KeepBoth => {
                    name = chosen_name(choice, folder, &name);
                    to = folder.join(&name);
                }
            }
        }

        let made = self.copy_as(from, &to, &of, replace, depth)?;
        self.check()?;
        Ok(made.then_some(name))
    }

    /// Refuses to put a link in the place of the file that it leads to: that would be the end of it.
    pub(crate) fn is_its_link(&mut self, to: &Path) -> Flow {
        let text = format!("\"{}\" is what this link leads to; it was kept", to.display());
        self.failed_with(to, &Error::new(Kind::Exists, text))
    }

    pub(crate) fn in_the_way(&mut self, to: &Path, of_folder: bool) -> Flow {
        let text = if of_folder {
            "A file is in the way of this folder"
        } else {
            "A folder is in the way of this file"
        };
        self.failed_with(to, &Error::new(Kind::Exists, text))
    }

    /// Copies `from` to `to`, whatever it is.  A link that says nothing gives the system's error.
    fn copy_as(
        &mut self,
        from: &Path,
        to: &Path,
        of: &Details,
        replace: bool,
        depth: u32,
    ) -> Flow<bool> {
        // Names of one file, all among what is copied, stay names of one file.
        let linked = (!of.is_folder() && of.nlink > 1).then_some((of.dev, of.ino));
        // The first copy may have been replaced since, by this very operation too.
        let first = linked.and_then(|file| self.links.get(&file)).filter(|(first, copy)| {
            sys::state(first).is_ok_and(|now| {
                now.is_same_file(copy) && (now.size, now.mtime_ns) == (copy.size, copy.mtime_ns)
            })
        });
        if let Some((first, _)) = first.filter(|_| !replace)
            && rustix::fs::linkat(CWD, first, CWD, to, AtFlags::empty()).is_ok()
        {
            self.done = self.done.saturating_add(of.bytes());
            return Ok(true);
        }
        let is_first = first.is_none();
        let made = match of.kind() {
            Type::Folder => self.copy_folder(from, to, of, replace, depth),
            Type::File => self.copy_file(from, to, of, replace),
            Type::Link => {
                let target = of.target.as_deref().unwrap_or_default();
                self.copy_node(from, to, of, replace, |path| {
                    rustix::fs::symlinkat(target, CWD, path)
                })
            }
            Type::Special => self.copy_node(from, to, of, replace, |path| {
                let kind = FileType::from_raw_mode(of.mode);
                rustix::fs::mknodat(CWD, path, kind, Mode::RUSR | Mode::WUSR, of.rdev)
            }),
        }?;
        if let Some(file) = linked.filter(|_| made && is_first)
            && let Ok(copy) = sys::state(to)
        {
            self.links.insert(file, (to.to_owned(), copy));
        }
        Ok(made)
    }
}

/// Is `from` a link that leads to the file `there`?
pub(crate) fn leads_to(from: &Path, of: &Details, there: &Details) -> bool {
    of.kind() == Type::Link
        && rustix::fs::stat(from).is_ok_and(|end| sys::details_of(&end).is_same_file(there))
}

/// "name (1).ext", or the first after it that is free in `folder`.
#[must_use]
pub(crate) fn first_free(folder: &Path, name: &OsStr) -> OsString {
    let mut numbers = 1..100_000;
    let free = numbers.find_map(|n| {
        let name = base::numbered_name(name, n);
        is_free(folder, &name).then_some(name)
    });
    // Whatever comes of a hundred thousand of them, nothing is replaced: that is up to the rename.
    free.unwrap_or_else(|| base::numbered_name(name, std::process::id()))
}

/// Renames in one folder or by whole paths, never replacing.
pub(crate) fn rename_free(from: &Path, to: &Path, of: &Details, plain: bool) -> Result<(), Errno> {
    rename_new(CWD, from.as_os_str(), to.as_os_str(), of.is_folder(), plain)
}

#[cfg(test)]
mod tests {
    use super::{FUSE, tells_late};

    /// Device numbers with and without a disk behind them: 0:60 and 8:1.
    const NO_DISK: u64 = 60;
    const DISK: u64 = 0x801;

    #[test]
    fn only_filesystems_on_the_network_tell_late() {
        assert!(tells_late(0x6969, NO_DISK), "NFS");
        assert!(tells_late(FUSE, NO_DISK), "sshfs");
        assert!(!tells_late(FUSE, DISK), "NTFS on a stick");
        assert!(!tells_late(0xEF53, DISK), "ext4");
        assert!(!tells_late(0x0102_1994, NO_DISK), "tmpfs");
    }
}
