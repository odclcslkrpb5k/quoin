//! Who uses a file: a look through `/proc` at this user's processes.
//!
//! The best sign is a process that has the file open, or something in its folder, or that watches one
//! of them for changes, as editors do. A program that does neither (it reads the file and lets go) can
//! only be told by its process.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

use rustix::fs::{major, minor};

/// A device and a file's number on it.
type Inode = (u64, u64);

/// The kernel cuts a process's name to this.
const COMM_MAX: usize = 15;

/// Launchers and interpreters: that one runs says nothing about which program does.
const GENERIC: [&str; 14] = [
    "sh",
    "bash",
    "dash",
    "env",
    "flatpak",
    "snap",
    "python",
    "python3",
    "perl",
    "gio",
    "exo-open",
    "xdg-open",
    "bwrap",
    "systemd-run",
];

pub(crate) fn is_generic(name: &OsStr) -> bool {
    GENERIC.iter().any(|&generic| name == generic)
}

/// What to look for.
#[derive(Debug)]
pub(crate) struct Wanted {
    pub(crate) id: u64,
    /// Anything that is open in here counts.
    folder: PathBuf,
    /// The folder and the file, to know who watches them.
    inodes: Vec<Inode>,
}

impl Wanted {
    pub(crate) fn new(id: u64, folder: PathBuf, copy: &Path) -> Self {
        let inode = |path: &Path| path.symlink_metadata().ok().map(|of| (of.dev(), of.ino()));
        let inodes = [inode(&folder), inode(copy)].into_iter().flatten().collect();
        Self { id, folder, inodes }
    }
}

/// How things were at one moment.
#[derive(Debug, Default)]
pub(crate) struct Usage {
    /// What another process uses.
    pub(crate) used: HashSet<u64>,
    /// The programs that run, by what they are called and what their processes are.
    names: HashSet<OsString>,
    /// The program of each process. Empty where it isn't known.
    programs: HashMap<u32, OsString>,
    /// The process groups that anything runs in.
    groups: HashSet<u32>,
}

impl Usage {
    /// Does a program of this name run?
    pub(crate) fn runs(&self, program: &OsStr) -> bool {
        let cut = program.as_bytes().get(..COMM_MAX).map(OsStr::from_bytes);
        self.names.contains(program) || cut.is_some_and(|cut| self.names.contains(cut))
    }

    /// What a process runs: nothing if that isn't known, and none if there is no such process.
    pub(crate) fn program(&self, process: u32) -> Option<&OsStr> {
        self.programs.get(&process).map(OsString::as_os_str)
    }

    /// What a look would have found: the copies that are used, and each process with its program.
    #[cfg(test)]
    pub(crate) fn found(used: &[u64], processes: &[(u32, &str)]) -> Self {
        let programs = processes.iter().map(|&(id, name)| (id, name.into()));
        Self {
            used: used.iter().copied().collect(),
            names: processes.iter().map(|&(_, name)| name.into()).collect(),
            programs: programs.collect(),
            groups: processes.iter().map(|&(id, _)| id).collect(),
        }
    }

    /// Does a process run that was started as a group of its own, or anything that it left behind?
    pub(crate) fn has_group(&self, process: u32) -> bool {
        self.programs.contains_key(&process) || self.groups.contains(&process)
    }
}

/// Does an inotify's description, as in `/proc/<pid>/fdinfo/<number>`, have a watch on it?
/// `inotify wd:1 ino:1a2b sdev:800003 mask:...`; there the device is `major << 20 | minor`.
fn watches(info: &str, files: &[Inode]) -> bool {
    info.lines().filter(|line| line.starts_with("inotify ")).any(|line| {
        let field = |name: &str| {
            let text = line.split(' ').find_map(|word| word.strip_prefix(name))?;
            u64::from_str_radix(text, 16).ok()
        };
        let (Some(number), Some(device)) = (field("ino:"), field("sdev:")) else { return false };
        files.iter().any(|&(dev, wanted)| {
            let of = (u64::from(major(dev)), u64::from(minor(dev)));
            wanted == number && of == (device >> 20, device & 0xF_FFFF)
        })
    })
}

/// Marks what one process uses.
fn look_at(process: &Path, wanted: &[Wanted], used: &mut HashSet<u64>) {
    for file in std::fs::read_dir(process.join("fd")).into_iter().flatten().flatten() {
        // Only what the link says: to ask for the file itself could wait on a dead file server.
        let Ok(target) = file.path().read_link() else { continue };
        if target.as_os_str() == "anon_inode:inotify" {
            let info = std::fs::read_to_string(process.join("fdinfo").join(file.file_name()));
            let info = info.unwrap_or_default();
            used.extend(wanted.iter().filter(|of| watches(&info, &of.inodes)).map(|of| of.id));
        } else {
            used.extend(wanted.iter().filter(|of| target.starts_with(&of.folder)).map(|of| of.id));
        }
    }
}

/// The program that a process runs, by its file's name.
fn program(process: &Path) -> Option<OsString> {
    let path = process.join("exe").read_link().ok()?;
    let name = path.file_name()?.as_bytes();
    let name = name.strip_suffix(b" (deleted)").unwrap_or(name);
    Some(OsString::from_vec(name.to_vec()))
}

/// The process group of one that runs. None if it has ended, but for its parent's taking note.
fn group(process: &Path) -> Option<u32> {
    // "12 (its name) S 1 12 ...": the state, the parent and the group. There may be anything in a name,
    // a ")" too.
    let text = std::fs::read(process.join("stat")).ok()?;
    let after = text.iter().rposition(|&byte| byte == b')')?.checked_add(1)?;
    let mut words = std::str::from_utf8(text.get(after..)?).ok()?.split_whitespace();
    if words.next()? == "Z" {
        return None;
    }
    words.nth(1)?.parse().ok()
}

/// Looks at every process of this user but this one: a window that shows the copy doesn't count.
pub(crate) fn look(wanted: &[Wanted]) -> Usage {
    let mut usage = Usage::default();
    let (user, this) = (rustix::process::getuid().as_raw(), std::process::id());
    for entry in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let id = entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok());
        let Some(id) = id else { continue };
        let process = entry.path();
        let is_ours = entry.metadata().is_ok_and(|of| of.uid() == user);
        if !is_ours {
            continue;
        }
        let Some(group) = group(&process) else { continue };
        usage.groups.insert(group);
        let program = program(&process);
        usage.names.extend(program.clone());
        if let Ok(name) = std::fs::read(process.join("comm")) {
            let name = name.strip_suffix(b"\n").unwrap_or(&name);
            usage.names.insert(OsString::from_vec(name.to_vec()));
        }
        usage.programs.insert(id, program.unwrap_or_default());
        if id != this {
            look_at(&process, wanted, &mut usage.used);
        }
    }
    usage
}

#[cfg(test)]
mod tests {
    use rustix::fs::makedev;

    use super::*;

    /// The kernel's own words.
    #[test]
    fn a_watch_is_found_by_device_and_number() {
        let info = "pos:\t0\nflags:\t02000000\nmnt_id:\t15\nino:\t1057\n\
            inotify wd:2 ino:1a2b sdev:800003 mask:fce ignored_mask:0 \
            fhandle-bytes:8 fhandle-type:1 f_handle:2b1a0000\n\
            inotify wd:1 ino:ff sdev:fd00001 mask:2 ignored_mask:0\n";
        assert!(watches(info, &[(makedev(8, 3), 0x1a2b)]));
        assert!(watches(info, &[(makedev(1, 1), 1), (makedev(253, 1), 0xff)]));
        assert!(!watches(info, &[(makedev(8, 3), 0xff)]));
        assert!(!watches(info, &[(makedev(8, 4), 0x1a2b)]));
        assert!(!watches("inotify wd:1 ino:zz sdev:1\n", &[(makedev(0, 1), 0)]));
        assert!(!watches("ino:ff sdev:fd00001\n", &[(makedev(253, 1), 0xff)]));
    }

    #[test]
    fn this_process_runs_and_does_not_count() {
        let folder = std::env::temp_dir().join(format!("quoin-usage-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        let copy = folder.join("copy");
        let _open = std::fs::File::create(&copy).unwrap();
        let wanted = [Wanted::new(7, folder.clone(), &copy)];
        let usage = look(&wanted);
        assert!(!usage.used.contains(&7));
        let own = usage.program(std::process::id()).unwrap();
        assert!(usage.runs(own));
        assert!(!usage.runs(OsStr::new("no such program")) && usage.program(0).is_none());
        assert!(usage.has_group(std::process::id()) && !usage.has_group(u32::MAX));

        let mut other = std::process::Command::new("sleep");
        let other = other.arg("60").current_dir(&folder);
        let mut other = other.stdin(std::fs::File::open(&copy).unwrap()).spawn().unwrap();
        assert!(look(&wanted).used.contains(&7));
        other.kill().unwrap();
        other.wait().unwrap();
        assert!(!look(&wanted).used.contains(&7));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
