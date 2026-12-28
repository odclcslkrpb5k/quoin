//! The trash, by the freedesktop.org specification (1.0) and as `GLib` does it, so that other programs
//! can show it, restore from it and empty it.

use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use base::{Details, Error, Kind, NAME_MAX};
use rustix::fs::{CWD, Mode};
use rustix::io::Errno;

use crate::place::{Temp, rename_new};
use crate::run::{Flow, Run};
use crate::sys::{self, Walk};
use crate::wall_time::WallTime;
use crate::{DEPTH_MAX, mounts};

/// What the note about a file in the trash is called: the file's name there, and this.
const NOTE_SUFFIX: &str = ".trashinfo";
/// "Sticky": in such a folder, everybody may delete only their own.
const STICKY: u32 = 0o1000;
/// Names tried in the trash before giving up.
const NAMES_TRIED: u32 = 100_000;

/// Whose trash.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Home {
    /// The home folder: what is on the same disk goes to the home trash.
    pub folder: PathBuf,
    /// The user's data folder, `~/.local/share`: the home trash is in there.
    pub data: PathBuf,
}

impl Home {
    /// As the environment has it, or else the system's list of users.
    #[must_use]
    pub fn from_env() -> Self {
        let folder = std::env::var_os("HOME").map(PathBuf::from).filter(|home| home.is_absolute());
        let folder = folder.unwrap_or_else(|| {
            let account = programs::account(rustix::process::getuid().as_raw());
            account.map(|account| account.home).unwrap_or_default()
        });
        let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
        let data = data.filter(|data| data.is_absolute());
        let data = data.unwrap_or_else(|| folder.join(".local/share"));
        Self { folder, data }
    }
}

/// Why it isn't in the trash.
enum Refused {
    /// There is none for it: the user may want it deleted instead.
    NoTrash,
    Failed(Error),
}

impl From<Errno> for Refused {
    fn from(errno: Errno) -> Self {
        Self::Failed(sys::error(errno))
    }
}

/// A trash, and how the paths in it are written.
struct Trash {
    folder: PathBuf,
    /// Paths are relative to this one. `None`: whole paths, in the home trash.
    top: Option<PathBuf>,
}

fn dev_of(folder: &Path) -> Result<u64, Errno> {
    rustix::fs::stat(folder).map(|st| st.st_dev)
}

fn make_folder(path: &Path) -> Result<(), Errno> {
    match rustix::fs::mkdir(path, Mode::RWXU) {
        Err(Errno::EXIST) => Ok(()),
        made => made,
    }
}

/// `path`, there or made now, if it is a folder of this user's.
fn own_folder(path: PathBuf, uid: u32) -> Option<PathBuf> {
    let is_ours = |details: &Details| details.is_folder() && details.uid == uid;
    if let Ok(details) = sys::state(&path) {
        return is_ours(&details).then_some(path);
    }
    rustix::fs::mkdir(&path, Mode::RWXU).ok()?;
    if sys::state(&path).is_ok_and(|details| is_ours(&details)) {
        return Some(path);
    }
    // On FAT, everything belongs to whoever mounted it.
    sys::may_fail(rustix::fs::rmdir(&path));
    None
}

/// Where the disk that `folder` is on begins.
fn top_of(folder: &Path, dev: u64) -> PathBuf {
    let ancestors = folder.ancestors().take_while(|above| dev_of(above) == Ok(dev));
    ancestors.last().unwrap_or(folder).to_owned()
}

/// The trash for something in `folder`, a path without links, on the disk `dev`.
fn trash_for(folder: &Path, dev: u64, home: &Home) -> Result<Trash, Refused> {
    if dev_of(&home.folder)? == dev {
        let folder = home.data.join("Trash");
        if let Err(why) = std::fs::create_dir_all(&home.data) {
            return Err(Refused::Failed(sys::io_error(&why).during("Can't make the trash")));
        }
        make_folder(&folder)?;
        return Ok(Trash { folder, top: None });
    }
    let top = top_of(folder, dev);
    let read = |path: &str| std::fs::read(path).unwrap_or_default();
    let mountinfo = read("/proc/self/mountinfo");
    if !mounts::may_have_trash(&mountinfo, &read("/etc/fstab"), top.as_os_str().as_bytes()) {
        return Err(Refused::NoTrash);
    }
    let uid = rustix::process::geteuid().as_raw();
    // One that the administrator made for everybody, or one of the user's own.
    let shared = top.join(".Trash");
    let is_shared = sys::state(&shared)
        .is_ok_and(|details| details.is_folder() && details.permissions() & STICKY != 0);
    let folder = is_shared
        .then(|| own_folder(shared.join(uid.to_string()), uid))
        .flatten()
        .or_else(|| own_folder(top.join(format!(".Trash-{uid}")), uid))
        .ok_or(Refused::NoTrash)?;
    Ok(Trash { folder, top: Some(top) })
}

fn hex_digit(four_bits: u8) -> char {
    char::from_digit(u32::from(four_bits), 16).unwrap_or('0').to_ascii_uppercase()
}

/// `path` as the note has it: everything but plain letters, digits and `-._~/` as `%XX`.
fn escaped(path: &OsStr) -> String {
    let mut out = String::with_capacity(path.len());
    for &byte in path.as_bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.extend([byte >> 4, byte & 0xF].map(hex_digit));
        }
    }
    out
}

/// The time now by the clock on the wall, as the note has it.
fn wall_clock() -> Option<String> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?;
    let now = WallTime::at(i64::try_from(now.as_secs()).ok()?)?;
    let (WallTime { year, month, day, .. }, time) = (now, now.time());
    Some(format!("{year:04}-{month:02}-{day:02}T{time}"))
}

/// The n-th name to try: "a.txt", "a.2.txt", "a.3.txt". A long one loses its beginning, so that the
/// note's name isn't too long.
fn name_in_trash(name: &OsStr, n: u32) -> OsString {
    let bytes = name.as_bytes();
    let number = if n == 1 { String::new() } else { format!(".{n}") };
    let room = NAME_MAX.saturating_sub(NOTE_SUFFIX.len()).saturating_sub(number.len());
    let mut kept = bytes;
    // The rest of a letter that lost its first byte goes as well.
    let is_cut = |kept: &[u8]| kept.first().is_some_and(|byte| byte & 0xC0 == 0x80);
    while kept.len() > room || (kept.len() < bytes.len() && is_cut(kept)) {
        kept = kept.get(1..).unwrap_or_default();
    }
    let dot = kept.iter().position(|&byte| byte == b'.').unwrap_or(kept.len());
    let (stem, extension) = kept.split_at_checked(dot).unwrap_or((kept, b""));
    OsString::from_vec([stem, number.as_bytes(), extension].concat())
}

/// Could the user empty this folder out of the trash again? Not if somebody else's folder in it holds
/// anything.
fn check_removable(folder: &OwnedFd, is_ours: bool, uid: u32, depth: u32) -> Result<(), Error> {
    if depth > DEPTH_MAX {
        return Err(crate::run::too_deep());
    }
    let walked = sys::each_name(folder, |name| {
        let shown = sys::name_of(name).display();
        if !is_ours {
            let text = format!("Unable to trash child file {shown}");
            return Err(Error::new(Kind::PermissionDenied, text));
        }
        match sys::state_at(folder, name) {
            Ok(details) if details.is_folder() => {
                let opened = sys::open_folder_at(folder, name);
                let child = opened.map_err(|errno| sys::error(errno).during(&shown.to_string()))?;
                check_removable(&child, details.uid == uid, uid, depth.saturating_add(1))
            }
            _ => Ok(()),
        }
    });
    walked.map_err(|walk| match walk {
        Walk::Read(errno) => sys::error(errno),
        Walk::Ended(why) => why,
    })
}

fn to_trash(path: &Path, home: &Home, plain: bool) -> Result<(), Refused> {
    let of = sys::state(path)?;
    let (folder, name) = sys::split(path);
    let folder =
        std::fs::canonicalize(folder).map_err(|why| Refused::Failed(sys::io_error(&why)))?;
    // The folder's disk, not the file's: overlayfs gives a file another number.
    let trash = trash_for(&folder, if of.is_folder() { of.dev } else { dev_of(&folder)? }, home)?;
    let (notes, files) = (trash.folder.join("info"), trash.folder.join("files"));
    if make_folder(&notes).and_then(|()| make_folder(&files)).is_err() {
        return Err(Refused::NoTrash);
    }
    let uid = rustix::process::geteuid().as_raw();
    if of.is_folder() && of.uid == uid {
        check_removable(&sys::open_folder_at(CWD, path)?, true, uid, 0).map_err(Refused::Failed)?;
    }

    let from = match &trash.top {
        // In the home trash as it was given.
        None => path.to_owned(),
        Some(top) => folder.strip_prefix(top).unwrap_or(&folder).join(name),
    };
    let when = wall_clock().unwrap_or_else(|| "9999-12-31T23:59:59".to_owned());
    let from = escaped(from.as_os_str());
    let text = format!("[Trash Info]\nPath={from}\nDeletionDate={when}\n");
    for n in 1..NAMES_TRIED {
        let name = name_in_trash(name, n);
        // Complete before it has its name: whoever shows the trash never reads half a note.
        let (temp, mut out) = Temp::file(&notes)?;
        out.write_all(text.as_bytes()).map_err(|why| Refused::Failed(sys::io_error(&why)))?;
        let mut note = name.clone();
        note.push(NOTE_SUFFIX);
        let note = notes.join(note);
        match temp.place(&note, false, plain) {
            Err(Errno::EXIST) => continue,
            placed => placed?,
        }
        let to = files.join(&name);
        let moved = rename_new(CWD, path.as_os_str(), to.as_os_str(), of.is_folder(), plain);
        if moved.is_ok() {
            return Ok(());
        }
        sys::may_fail(rustix::fs::unlink(&note));
        match moved {
            // A file without a note is in the way: it stays, as whoever left it may want it.
            Ok(()) | Err(Errno::EXIST) => {}
            // The same disk, mounted twice.
            Err(Errno::XDEV) => return Err(Refused::NoTrash),
            Err(errno) => return Err(errno.into()),
        }
    }
    Err(Errno::EXIST.into())
}

impl Run<'_> {
    pub(crate) fn trash(&mut self, path: &Path) -> Flow {
        match to_trash(path, &self.settings.home, self.settings.trial.plain_rename) {
            Ok(()) => {
                self.progress(1, path);
                Ok(())
            }
            Err(Refused::NoTrash) if self.hooks.untrashable(path) => self.delete(path),
            Err(Refused::NoTrash) => {
                self.incomplete = true;
                self.check()
            }
            Err(Refused::Failed(why)) => self.failed(path, "Can't move to the trash:", why),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    use rustix::fs::CWD;

    use super::{check_removable, dev_of, escaped, name_in_trash, own_folder, top_of};
    use crate::{DEPTH_MAX, sys};

    #[test]
    fn paths_are_written_as_glib_writes_them() {
        assert_eq!(escaped(OsStr::new("/a b/ü~-._x+&%")), "/a%20b/%C3%BC~-._x%2B%26%25");
    }

    #[test]
    fn a_second_one_gets_a_number_before_all_its_extensions() {
        assert_eq!(name_in_trash(OsStr::new("a.tar.gz"), 1), "a.tar.gz");
        assert_eq!(name_in_trash(OsStr::new("a.tar.gz"), 3), "a.3.tar.gz");
        assert_eq!(name_in_trash(OsStr::new("plain"), 2), "plain.2");
    }

    #[test]
    fn a_long_name_loses_its_beginning_and_no_half_letters() {
        // 255 bytes at most, and ".trashinfo" has 10 of them.
        let fits = "a".repeat(245);
        assert_eq!(name_in_trash(OsStr::new(&fits), 1), *fits);
        assert_eq!(name_in_trash(OsStr::new(&"a".repeat(246)), 1), *fits);
        // Two bytes each: the 123rd would be cut in half.
        assert_eq!(name_in_trash(OsStr::new(&"ü".repeat(127)), 1), *"ü".repeat(122));
        // One that began like that stays as it is.
        let strange = OsStr::from_bytes(b"\x80a");
        assert_eq!(name_in_trash(strange, 1), strange);
    }

    #[test]
    fn a_trash_is_a_folder_of_the_users_own() {
        let root = std::env::temp_dir().join(format!("quoin-own-{}", std::process::id()));
        std::fs::create_dir(&root).expect("a folder");
        let uid = rustix::process::geteuid().as_raw();
        let other = uid.wrapping_add(1);
        let (new, file, link) = (root.join("new"), root.join("file"), root.join("link"));
        assert_eq!(own_folder(new.clone(), other), None);
        assert!(!new.exists(), "what isn't ours in the end is taken away again");
        assert_eq!(own_folder(new.clone(), uid), Some(new.clone()));
        assert_eq!(own_folder(new.clone(), uid), Some(new.clone()), "it is there already");
        assert_eq!(own_folder(new.clone(), other), None);
        std::fs::write(&file, "").expect("a file");
        std::os::unix::fs::symlink(&new, &link).expect("a link");
        assert_eq!(own_folder(file, uid), None);
        assert_eq!(own_folder(link, uid), None);
        std::fs::remove_dir_all(&root).expect("cleaned up");
    }

    #[test]
    fn what_could_not_be_emptied_again_is_not_trashed() {
        let root = std::env::temp_dir().join(format!("quoin-removable-{}", std::process::id()));
        std::fs::create_dir_all(root.join("child")).expect("folders");
        std::fs::write(root.join("file"), "").expect("a file");
        let uid = rustix::process::geteuid().as_raw();
        let other = uid.wrapping_add(1);
        let check = |is_ours, uid, depth| {
            let folder = sys::open_folder_at(CWD, &root).expect("a folder");
            check_removable(&folder, is_ours, uid, depth).is_ok()
        };
        assert!(check(true, other, 0), "a folder of somebody else's, but empty");
        assert!(!check(false, uid, 0));
        std::fs::write(root.join("child/file"), "").expect("a file");
        assert!(check(true, uid, 0));
        assert!(!check(true, other, 0), "it holds something");
        assert!(check(true, uid, DEPTH_MAX - 1));
        assert!(!check(true, uid, DEPTH_MAX), "its child is too deep");
        std::fs::remove_dir_all(&root).expect("cleaned up");
    }

    #[test]
    fn a_disk_begins_where_it_is_mounted() {
        let inside = Path::new("/proc/self/task");
        let dev = dev_of(inside).expect("there is one");
        assert_eq!(top_of(inside, dev), Path::new("/proc"));
    }

    #[test]
    fn a_long_name_loses_its_beginning_and_keeps_whole_letters() {
        let long = format!("{}.txt", "ü".repeat(125)); // 254 bytes
        let short = name_in_trash(OsStr::new(&long), 12);
        let short = short.to_str().expect("still UTF-8");
        assert!(short.len() <= 245 && short.len() > 240, "{}", short.len());
        assert!(short.ends_with("ü.12.txt") && short.starts_with('ü'));
    }
}
