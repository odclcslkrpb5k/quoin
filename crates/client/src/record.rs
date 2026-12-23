//! What is known of a file of another machine that is edited here. Each one is a copy in the cache:
//!
//! - `<id>/<name>`: the copy that the program edits.
//! - `<id>.ini`: where it came from, and how things were there and here when they were last alike.
//! - `<id>.lock`: locked by the Quoin that watches it.
//!
//! A copy that isn't as it was then has been saved, whenever that was: also after Quoin ended.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::ErrorKind;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use base::{Error, Kind, Token, Type, check_name, from_hex, to_hex};
use logic::{Host, KeyFile, Place};
use rustix::fs::{FlockOperation, OFlags, flock};

use crate::system;

/// The only group in a record.
const GROUP: &str = "Edit";
/// Names tried for a new folder. They have the time in them, so the first is free.
const NAMES_MAX: u32 = 1000;

/// Which file it is, and how it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Record {
    /// The name of the copy's folder.
    pub(crate) id: String,
    /// The copy's name.
    pub(crate) name: OsString,
    /// The file there, links followed.
    pub(crate) real: Place,
    /// Who answered as that machine, and as which user.
    pub(crate) machine: String,
    pub(crate) uid: u32,
    /// The program it was opened with, for people. Empty if unknown.
    pub(crate) app: String,
    /// The file there, when it was last fetched or written.
    pub(crate) base: Token,
    /// The copy then, or when the user decided against writing it.
    pub(crate) synced: Token,
    /// The user decided against writing it. Then the copy is the only one, and is never deleted.
    pub(crate) is_declined: bool,
}

/// The keys of a file's state, after "Base" or "Synced".
const STATE: [&str; 6] = ["Dev", "Ino", "Size", "Nlink", "MtimeNs", "CtimeNs"];

fn put_token(file: &mut KeyFile, prefix: &str, token: &Token) {
    let values = [
        token.dev.to_string(),
        token.ino.to_string(),
        token.size.to_string(),
        token.nlink.to_string(),
        token.mtime_ns.to_string(),
        token.ctime_ns.to_string(),
    ];
    for (key, value) in STATE.iter().zip(values) {
        file.set(GROUP, &format!("{prefix}{key}"), &value);
    }
}

impl Record {
    fn to_text(&self) -> String {
        let mut file = KeyFile::default();
        let real = OsStr::from_bytes(self.real.path_there());
        for (key, value) in [
            ("Name", to_hex(&self.name)),
            ("Host", self.real.host().map(|host| host.as_str().to_owned()).unwrap_or_default()),
            ("MachineId", self.machine.clone()),
            ("Uid", self.uid.to_string()),
            ("Remote", to_hex(real)),
            ("App", self.app.clone()),
        ] {
            file.set(GROUP, key, &value);
        }
        put_token(&mut file, "Base", &self.base);
        put_token(&mut file, "Synced", &self.synced);
        if self.is_declined {
            file.set(GROUP, "Declined", "true");
        }
        file.to_string()
    }

    /// None if any of it is missing or can't be: where an upload goes depends on it.
    fn parse(id: &str, text: &str) -> Option<Self> {
        let file = KeyFile::parse(text).ok()?;
        let get = |key: &str| file.text(GROUP, key)?.ok();
        let token = |prefix: &str| {
            let get = |key: &str| get(&format!("{prefix}{key}"));
            Some(Token {
                dev: get("Dev")?.parse().ok()?,
                ino: get("Ino")?.parse().ok()?,
                size: get("Size")?.parse().ok()?,
                nlink: get("Nlink")?.parse().ok()?,
                mtime_ns: get("MtimeNs")?.parse().ok()?,
                ctime_ns: get("CtimeNs")?.parse().ok()?,
            })
        };
        let name = from_hex(OsStr::new(&get("Name")?))?;
        check_name(&name).ok()?;
        let remote = PathBuf::from(from_hex(OsStr::new(&get("Remote")?))?);
        Some(Self {
            id: id.to_owned(),
            name,
            real: Place::there(&Host::new(&get("Host")?)?, &remote)?,
            machine: get("MachineId")?,
            uid: get("Uid")?.parse().ok()?,
            app: get("App")?,
            base: token("Base")?,
            synced: token("Synced")?,
            is_declined: get("Declined").is_some(),
        })
    }
}

/// While this is there, no other Quoin touches the copy.
#[derive(Debug)]
pub(crate) struct Lock(File);

impl Drop for Lock {
    fn drop(&mut self) {
        // Closing it isn't enough: a program that is being started on another thread has all of this
        // one's files for a moment, and with them the lock. If this fails, closing it is what is left.
        flock(&self.0, FlockOperation::Unlock).unwrap_or_default();
    }
}

/// A copy that was changed and is nowhere else.
pub(crate) type Unsent = (Record, Lock);

/// The folder that the copies are in, `~/.cache/quoin/remote`.
#[derive(Clone, Debug)]
pub(crate) struct Store(PathBuf);

impl Store {
    pub(crate) fn new(cache: &Path) -> Self {
        Self(cache.join("quoin/remote"))
    }

    pub(crate) fn folder(&self, record: &Record) -> PathBuf {
        self.0.join(&record.id)
    }

    pub(crate) fn copy(&self, record: &Record) -> PathBuf {
        self.folder(record).join(&record.name)
    }

    fn beside(&self, id: &str, extension: &str) -> PathBuf {
        self.0.join(format!("{id}.{extension}"))
    }

    /// A new folder for one copy, that nobody else may look into.
    pub(crate) fn new_folder(&self) -> Result<PathBuf, Error> {
        let failed = |why: std::io::Error| {
            system(&why).during(&format!("Can't make a folder in {}", self.0.display()))
        };
        let mut private = std::fs::DirBuilder::new();
        private.mode(0o700);
        private.recursive(true).create(&self.0).map_err(failed)?;
        private.recursive(false);
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
        for number in 0..NAMES_MAX {
            let name = format!("{:x}-{:x}-{number}", now.as_nanos(), std::process::id());
            let folder = self.0.join(name);
            match private.create(&folder) {
                Ok(()) => return Ok(folder),
                Err(why) if why.kind() == ErrorKind::AlreadyExists => {}
                Err(why) => return Err(failed(why)),
            }
        }
        Err(failed(ErrorKind::AlreadyExists.into()))
    }

    /// Whole or not at all, even if the machine stops.
    pub(crate) fn save(&self, record: &Record) -> Result<(), Error> {
        fs::write_whole(&self.beside(&record.id, "ini"), record.to_text().as_bytes())
    }

    fn load(&self, id: &str) -> Option<Record> {
        Record::parse(id, &std::fs::read_to_string(self.beside(id, "ini")).ok()?)
    }

    /// None if another Quoin has it.
    pub(crate) fn lock(&self, id: &str) -> Option<Lock> {
        let path = self.beside(id, "lock");
        let mut options = File::options();
        options.write(true).create(true).truncate(false).mode(0o600);
        let flags = OFlags::NOFOLLOW.bits().cast_signed();
        let file = options.custom_flags(flags).open(&path).ok()?;
        flock(&file, FlockOperation::NonBlockingLockExclusive).ok()?;
        // Whoever had it may have deleted it since it was opened: then it locks nothing.
        let (locked, there) = (file.metadata().ok()?, path.symlink_metadata().ok()?);
        (locked.ino() == there.ino() && locked.dev() == there.dev()).then_some(Lock(file))
    }

    /// The copy's state, if it was saved since it was last alike. A copy that isn't there has not
    /// been: many programs take it away for a moment when they save.
    pub(crate) fn changed(&self, record: &Record) -> Option<Token> {
        let now = fs::details(&self.copy(record)).ok().filter(|now| now.kind() == Type::File)?;
        let now = now.token();
        (!now.is_same(&record.synced)).then_some(now)
    }

    /// Deletes all of it. What can't be deleted now can be next time.
    fn remove(&self, id: &str, lock: Lock) {
        drop(std::fs::remove_dir_all(self.0.join(id)));
        for extension in ["ini", "lock"] {
            drop(std::fs::remove_file(self.beside(id, extension)));
        }
        drop(lock);
    }

    /// What earlier ones left: the copies that were never sent, with their locks. Those that were,
    /// and folders without a record, are deleted when they are older than `keep`; what the user
    /// decided against sending is not.
    pub(crate) fn left_behind(&self, keep: Duration) -> Vec<Unsent> {
        let mut unsent = Vec::new();
        let limit = SystemTime::now().checked_sub(keep).unwrap_or(SystemTime::UNIX_EPOCH);
        for entry in std::fs::read_dir(&self.0).into_iter().flatten().flatten() {
            let (Ok(name), Ok(of)) = (entry.file_name().into_string(), entry.metadata()) else {
                continue;
            };
            let is_old = of.modified().is_ok_and(|time| time < limit);
            if of.is_dir() {
                if is_old
                    && !self.beside(&name, "ini").exists()
                    && let Some(lock) = self.lock(&name)
                {
                    self.remove(&name, lock);
                }
                continue;
            }
            let Some(id) = name.strip_suffix(".ini") else { continue };
            let Some(lock) = self.lock(id) else { continue };
            // One that can't be read stays: the copy may be all that is left of somebody's work.
            let Some(record) = self.load(id) else { continue };
            if self.changed(&record).is_some() {
                unsent.push((record, lock));
            } else if is_old && !record.is_declined {
                self.remove(id, lock);
            }
        }
        unsent
    }
}

/// For a copy whose changes would go nowhere: only to look at.
pub(crate) fn make_read_only(copy: &Path) -> Result<(), Error> {
    let details = fs::details(copy)?;
    if details.kind() != Type::File {
        return Err(Error::new(Kind::NotRegularFile, "Not a file"));
    }
    fs::set_permissions(copy, details.permissions() & 0o555)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the C version writes it: the two share their cache.
    const TEXT: &str = "[Edit]\n\
        Name=6e6f7465732e747874\n\
        Host=me@ws\n\
        MachineId=0123456789abcdef\n\
        Uid=1000\n\
        Remote=2f686f6d652f6d652f6e6f7465732e747874\n\
        App=\\sText\\\\Editor\n\
        BaseDev=2049\nBaseIno=18446744073709551615\nBaseSize=5\nBaseNlink=1\n\
        BaseMtimeNs=-1\nBaseCtimeNs=1700000000000000000\n\
        SyncedDev=66\nSyncedIno=7\nSyncedSize=5\nSyncedNlink=1\n\
        SyncedMtimeNs=3\nSyncedCtimeNs=4\n";

    #[test]
    fn a_record_is_what_the_c_version_writes() {
        let record = Record::parse("Ab12", TEXT).unwrap();
        assert_eq!((record.name.as_os_str(), record.uid), (OsStr::new("notes.txt"), 1000));
        assert_eq!(record.real.to_string(), "me@ws:/home/me/notes.txt");
        assert_eq!((record.app.as_str(), record.base.ino), (" Text\\Editor", u64::MAX));
        assert_eq!((record.base.mtime_ns, record.synced.ctime_ns), (-1, 4));
        assert_eq!(record.to_text(), TEXT);
    }

    #[test]
    fn a_damaged_record_is_refused() {
        for (from, to) in [
            ("Host=me@ws", "Host=-oProxyCommand=touch /tmp/x"),
            ("Host=me@ws\n", ""),
            ("Name=6e6f7465732e747874", "Name=2e2e"),
            ("Name=6e6f7465732e747874", "Name=612f62"),
            ("Name=6e6f7465732e747874", "Name=6E"),
            ("Remote=2f686f", "Remote=686f"),
            ("Uid=1000", "Uid=4294967296"),
            ("Uid=1000", "Uid=-1"),
            ("BaseSize=5\n", ""),
            ("SyncedIno=7", "SyncedIno=x"),
            ("[Edit]", "[Other]"),
        ] {
            assert!(TEXT.contains(from), "{from}");
            assert_eq!(Record::parse("Ab12", &TEXT.replacen(from, to, 1)), None, "{to}");
        }
    }
}
