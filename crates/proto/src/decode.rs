//! From bytes to messages. Everything here comes from another machine.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;

use base::{
    Choice, Details, Entry, EntryKind, Error, GitCommit, GitFile, GitFolder, GitState, Info,
    NAME_MAX, Scan, Token, Type, check_name, to_shown,
};

use crate::frame::{Frame, Kind, is_build};
use crate::message::{Hello, Message, Question, Work, fits_in_a_job};
use crate::{
    BUILD_MAX, COMMIT_TIME_MAX, DATA_MAX, ERROR_CODES, MACHINE_MAX, Malformed, PATH_MAX, TEXT_MAX,
    USER_MAX,
};

type Read<T> = Result<T, Malformed>;

/// The highest errno.
const ERRNO_MAX: u32 = 4095;
/// The permissions that a job may set.
const RWX: u32 = 0o777;

/// What a frame says.
///
/// # Errors
/// `Malformed`.
pub fn decode(frame: &Frame<'_>) -> Read<Message> {
    let mut r = Reader { left: frame.payload };
    let message = match frame.kind {
        Kind::Hello if frame.channel == 0 => Message::Hello(r.hello()?),
        Kind::Hello => return Err(Malformed),
        Kind::Scan => Message::Scan(r.scan()?),
        Kind::Git => r.git_folder()?,
        Kind::Info => Message::Info(r.info()?),
        Kind::Resolved => Message::Resolved(r.path()?),
        Kind::Pong => Message::Pong,
        Kind::Question => Message::Question(r.question()?),
        Kind::Progress => {
            Message::Progress { done: r.u64()?, total: r.u64()?, current: r.string(PATH_MAX)? }
        }
        Kind::Created => Message::Created(r.list(Reader::name)?),
        Kind::Uploaded => Message::Uploaded(r.token()?),
        Kind::Done => Message::Done,
        Kind::Failed => Message::Failed(r.error()?),
        Kind::Listing => r.listing()?,
        Kind::Stated => Message::Stated(r.details(|r| r.string(0)).map(|(_, details)| details)?),
        Kind::Data => Message::Data(r.data()?),
        Kind::End => Message::End { has_changed: r.flag()?, was_read: r.token()? },
        Kind::Removed => Message::Removed,
        Kind::Watch => Message::Watch(r.path()?),
        Kind::Unwatch => Message::Unwatch,
        Kind::GetInfo => Message::GetInfo(r.path()?),
        Kind::Resolve => Message::Resolve(r.path()?),
        Kind::Ping => Message::Ping,
        Kind::Session => Message::Session { keeps_record: r.flag()? },
        Kind::Forget => Message::Forget,
        Kind::Sources => Message::Sources(r.list(Reader::path)?),
        Kind::Job => Message::Job(r.job()?),
        Kind::Answer => Message::Answer { choice: r.choice()?, for_all: r.flag()? },
        Kind::List => Message::List { session: r.u64()?, path: r.path()? },
        Kind::Lstat => Message::Lstat { session: r.u64()?, path: r.path()? },
        Kind::Read => Message::Read { session: r.u64()?, path: r.path()?, credit: r.u32()? },
        Kind::Credit => Message::Credit(r.u32()?),
        Kind::Remove => Message::Remove { session: r.u64()?, path: r.path()? },
        Kind::Cancel => Message::Cancel,
    };
    // All of it is used up, or it isn't what it says it is.
    if r.left.is_empty() { Ok(message) } else { Err(Malformed) }
}

/// Bits that say what is there. Each is taken once, and none may be left.
struct Flags(u8);

impl Flags {
    const fn take(&mut self, bit: u8) -> bool {
        let is_set = self.0 & bit != 0;
        self.0 &= !bit;
        is_set
    }

    const fn end(&self) -> Read<()> {
        if self.0 == 0 { Ok(()) } else { Err(Malformed) }
    }
}

struct Reader<'a> {
    left: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take<const N: usize>(&mut self) -> Read<[u8; N]> {
        let (taken, left) = self.left.split_first_chunk().ok_or(Malformed)?;
        self.left = left;
        Ok(*taken)
    }

    fn u8(&mut self) -> Read<u8> {
        self.take().map(u8::from_le_bytes)
    }

    fn u16(&mut self) -> Read<u16> {
        self.take().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Read<u32> {
        self.take().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Read<u64> {
        self.take().map(u64::from_le_bytes)
    }

    fn i64(&mut self) -> Read<i64> {
        self.take().map(i64::from_le_bytes)
    }

    fn flag(&mut self) -> Read<bool> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Malformed),
        }
    }

    fn flags(&mut self) -> Read<Flags> {
        self.u8().map(Flags)
    }

    /// At most `max` bytes, their number first, and no NUL among them.
    fn bytes(&mut self, max: usize) -> Read<&'a [u8]> {
        let length = usize::from(self.u16()?);
        let (taken, left) = self.left.split_at_checked(length).ok_or(Malformed)?;
        self.left = left;
        if length <= max && !taken.contains(&0) { Ok(taken) } else { Err(Malformed) }
    }

    fn string(&mut self, max: usize) -> Read<OsString> {
        self.bytes(max).map(|bytes| OsString::from_vec(bytes.to_vec()))
    }

    /// An absolute path.
    fn path(&mut self) -> Read<PathBuf> {
        let bytes = self.bytes(PATH_MAX)?;
        if bytes.starts_with(b"/") { Ok(OsStr::from_bytes(bytes).into()) } else { Err(Malformed) }
    }

    /// The name of one file, never a way out of the folder.
    fn name(&mut self) -> Read<OsString> {
        let name = self.string(NAME_MAX)?;
        if check_name(&name).is_ok() { Ok(name) } else { Err(Malformed) }
    }

    /// Something to be shown.
    fn text(&mut self, max: usize) -> Read<String> {
        self.bytes(max).map(to_shown)
    }

    fn if_there<T>(
        &mut self,
        is_there: bool,
        read: impl FnOnce(&mut Self) -> Read<T>,
    ) -> Read<Option<T>> {
        if is_there { read(self).map(Some) } else { Ok(None) }
    }

    /// `count` of them. Memory grows with what is really there, not with what the number says.
    fn repeated<T>(&mut self, count: u32, read: impl Fn(&mut Self) -> Read<T>) -> Read<Vec<T>> {
        (0..count).map(|_| read(self)).collect()
    }

    /// Their number, and then at least one.
    fn list<T>(&mut self, read: impl Fn(&mut Self) -> Read<T>) -> Read<Vec<T>> {
        let count = self.u32()?;
        if count == 0 { Err(Malformed) } else { self.repeated(count, read) }
    }

    fn hello(&mut self) -> Read<Hello> {
        let version = self.u32()?;
        let build = self.text(BUILD_MAX)?;
        let machine = self.text(MACHINE_MAX)?;
        if !is_build(&build) || !machine.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Malformed);
        }
        Ok(Hello { version, build, machine, uid: self.u32()?, home: self.path()? })
    }

    fn error(&mut self) -> Read<Error> {
        let code = self.u32()?;
        if code >= ERROR_CODES {
            return Err(Malformed);
        }
        let kind = base::Kind::from_code(code);
        Ok(Error { kind, text: self.text(TEXT_MAX)? })
    }

    fn token(&mut self) -> Read<Token> {
        Ok(Token {
            dev: self.u64()?,
            ino: self.u64()?,
            size: self.u64()?,
            nlink: self.u64()?,
            mtime_ns: self.i64()?,
            ctime_ns: self.i64()?,
        })
    }

    fn data(&mut self) -> Read<Vec<u8>> {
        let all = std::mem::take(&mut self.left);
        if all.len() <= DATA_MAX { Ok(all.to_vec()) } else { Err(Malformed) }
    }

    /// A file's details, after its name as `name` reads it.
    fn details(&mut self, name: impl Fn(&mut Self) -> Read<OsString>) -> Read<(OsString, Details)> {
        let name = name(self)?;
        let mut of = Details {
            mode: self.u32()?,
            uid: self.u32()?,
            gid: self.u32()?,
            nlink: self.u64()?,
            size: self.u64()?,
            dev: self.u64()?,
            ino: self.u64()?,
            rdev: self.u64()?,
            atime_ns: self.i64()?,
            mtime_ns: self.i64()?,
            ctime_ns: self.i64()?,
            target: None,
        };
        // A link says something, and nothing else does.
        let target = self.string(PATH_MAX)?;
        let is_link = of.kind() == Type::Link;
        if is_link == target.is_empty() || !of.has_known_type() || i64::try_from(of.size).is_err() {
            return Err(Malformed);
        }
        of.target = is_link.then_some(target);
        Ok((name, of))
    }

    fn listing(&mut self) -> Read<Message> {
        let is_last = self.flag()?;
        let count = self.u32()?;
        let entries = self.repeated(count, |r| r.details(Self::name))?;
        let mut names: Vec<&OsStr> = entries.iter().map(|(name, _)| name.as_os_str()).collect();
        names.sort_unstable();
        if names.is_sorted_by(|a, b| a != b) {
            Ok(Message::Listing { entries, is_last })
        } else {
            Err(Malformed)
        }
    }

    fn entry(&mut self) -> Read<Entry> {
        let name = self.name()?;
        let kind = match self.u8()? {
            0 => EntryKind::File,
            1 => EntryKind::Folder,
            2 => EntryKind::CharDevice,
            3 => EntryKind::BlockDevice,
            4 => EntryKind::Pipe,
            5 => EntryKind::Socket,
            6 => EntryKind::BrokenLink,
            _ => return Err(Malformed),
        };
        let mut flags = self.flags()?;
        let (is_link, is_unreadable, may_run) = (flags.take(1), flags.take(2), flags.take(4));
        flags.end()?;
        let is_executable = may_run && kind == EntryKind::File;
        let (size, mtime_ns) = (self.u64()?, self.i64()?);
        Ok(Entry { name, kind, is_link, is_unreadable, is_executable, size, mtime_ns })
    }

    fn scan(&mut self) -> Read<Scan> {
        let kind = self.u8()?;
        let mut flags = self.flags()?;
        let (is_first, is_last, is_live) = (flags.take(1), flags.take(2), flags.take(4));
        let has_free = flags.take(8);
        flags.end()?;
        let free = has_free.then_some(self.u64()?);
        let error = self.u32()?;
        let count = self.u32()?;
        let removed = self.repeated(count, Self::name)?;
        let count = self.u32()?;
        let entries = self.repeated(count, Self::entry)?;
        match (kind, error) {
            (0, 0) if removed.is_empty() => {
                Ok(Scan::Chunk { is_first, is_last, is_live, free, entries })
            }
            (1, 0) => Ok(Scan::Change { free, removed, entries }),
            (2, 1..=ERRNO_MAX) if removed.is_empty() && entries.is_empty() => {
                u16::try_from(error).map(Scan::Failed).or(Err(Malformed))
            }
            (3, 0) if removed.is_empty() && entries.is_empty() => Ok(Scan::Gone),
            _ => Err(Malformed),
        }
    }

    fn git_state(&mut self) -> Read<GitState> {
        match self.u8()? {
            0 => Ok(GitState::None),
            1 => Ok(GitState::Ignored),
            2 => Ok(GitState::Untracked),
            3 => Ok(GitState::Added),
            4 => Ok(GitState::Staged),
            5 => Ok(GitState::Modified),
            6 => Ok(GitState::Conflict),
            _ => Err(Malformed),
        }
    }

    fn git_folder(&mut self) -> Read<Message> {
        let mut flags = self.flags()?;
        let (has_error, is_in_a_work_tree) = (flags.take(1), flags.take(4));
        let (has_summary, has_upstream, more) = (flags.take(8), flags.take(16), flags.take(32));
        flags.end()?;
        let others = self.git_state()?;
        let error = self.if_there(has_error, |r| r.text(TEXT_MAX))?;
        let summary = self.if_there(has_summary, |r| r.text(TEXT_MAX))?;
        let upstream = self.if_there(has_upstream, |r| r.text(TEXT_MAX))?;
        let count = self.u32()?;
        let mut names = self.repeated(count, |r| Ok((r.name()?, r.git_state()?)))?;
        names.sort_unstable();
        let each = names.iter().map(|(name, _)| name);
        // Each once, and only if there is something to say of it.
        if !each.is_sorted_by(|a, b| a != b) || names.iter().any(|(_, s)| *s == GitState::None) {
            return Err(Malformed);
        }
        let folder = GitFolder { error, summary, upstream, names, others };
        if is_in_a_work_tree {
            Ok(Message::Git { folder: Some(folder), more })
        } else if folder == GitFolder::default() && !more {
            Ok(Message::Git { folder: None, more })
        } else {
            Err(Malformed)
        }
    }

    fn git_file(&mut self) -> Read<GitFile> {
        let mut flags = self.flags()?;
        let (has_failed, has_commit) = (flags.take(1), flags.take(2));
        flags.end()?;
        if has_failed {
            return if has_commit {
                Err(Malformed)
            } else {
                self.text(TEXT_MAX).map(GitFile::Failed)
            };
        }
        let (state, branch) = (self.git_state()?, self.text(TEXT_MAX)?);
        let commit = self.if_there(has_commit, |r| {
            Ok(GitCommit {
                hash: r.text(TEXT_MAX)?,
                author: r.text(TEXT_MAX)?,
                time: r.i64()?,
                subject: r.text(TEXT_MAX)?,
            })
        })?;
        if commit.as_ref().is_some_and(|c| !(0..=COMMIT_TIME_MAX).contains(&c.time)) {
            return Err(Malformed);
        }
        Ok(GitFile::Known { state, branch, commit })
    }

    fn info(&mut self) -> Read<Info> {
        let mut flags = self.flags()?;
        let (is_link, dangling) = (flags.take(1), flags.take(2));
        let has_btime = flags.take(4);
        let (has_owner, has_group) = (flags.take(8), flags.take(16));
        let (has_target, has_git) = (flags.take(32), flags.take(64));
        flags.end()?;
        if has_target && !is_link {
            return Err(Malformed);
        }
        let (mode, size) = (self.u32()?, self.u64()?);
        let (uid, gid) = (self.u32()?, self.u32()?);
        let (atime_ns, mtime_ns, ctime_ns) = (self.i64()?, self.i64()?, self.i64()?);
        let btime_ns = has_btime.then_some(self.i64()?);
        let owner = self.if_there(has_owner, |r| r.text(USER_MAX))?;
        let group = self.if_there(has_group, |r| r.text(USER_MAX))?;
        // A link that couldn't be read says nothing.
        let target = self.if_there(has_target, |r| r.string(PATH_MAX))?;
        let link = is_link.then(|| target.unwrap_or_default());
        let git = self.if_there(has_git, Self::git_file)?;
        Ok(Info {
            link,
            dangling,
            mode,
            size,
            uid,
            gid,
            owner,
            group,
            atime_ns,
            mtime_ns,
            ctime_ns,
            btime_ns,
            git,
        })
    }

    fn question(&mut self) -> Read<Question> {
        let kind = self.u8()?;
        let flag = self.flag()?;
        let path = self.path()?;
        match (kind, flag) {
            (0, to_is_folder) => {
                Ok(Question::Conflict { from: path, to: self.path()?, to_is_folder })
            }
            (1, false) => Ok(Question::Failed { path, error: self.error()? }),
            (2, false) => Ok(Question::Untrashable(path)),
            (3, is_linked) => Ok(Question::Upload { path, is_linked }),
            _ => Err(Malformed),
        }
    }

    fn choice(&mut self) -> Read<Choice> {
        match self.u8()? {
            0 => Ok(Choice::Replace),
            1 => Ok(Choice::Skip),
            2 => Ok(Choice::KeepBoth),
            3 => Ok(Choice::Cancel),
            _ => Err(Malformed),
        }
    }

    fn job(&mut self) -> Read<Work> {
        let kind = self.u8()?;
        let is_from_asker = self.flag()?;
        let from_asker = is_from_asker.then_some(self.u64()?);
        let target = self.string(PATH_MAX)?;
        let opened = self.token()?;
        let name = self.string(NAME_MAX)?;
        let rwx = self.u32()?;
        let count = self.u16()?;
        let command = self.repeated(u32::from(count), |r| r.string(PATH_MAX))?;

        // Whatever a kind of job has no use for has to be empty.
        let (has_target, has_name) = (!target.is_empty(), !name.is_empty());
        let (has_rwx, has_command) = (rwx != 0, !command.is_empty());
        let is_only =
            |wants: [bool; 5]| wants == [is_from_asker, has_target, has_name, has_rwx, has_command];
        let folder = || {
            let is_absolute = target.as_bytes().starts_with(b"/");
            if is_absolute { Ok(PathBuf::from(&target)) } else { Err(Malformed) }
        };
        let a_name = || if check_name(&name).is_ok() { Ok(name.clone()) } else { Err(Malformed) };
        let plain = [false; 5];
        let onto = [is_from_asker, true, false, false, false];
        let new = [false, true, true, false, false];
        Ok(match kind {
            0 if is_only(onto) => Work::Copy { into: folder()?, from_asker },
            1 if is_only(onto) => Work::Move { into: folder()?, from_asker },
            2 if is_only(plain) => Work::Trash,
            3 if is_only(plain) => Work::Delete,
            4 if is_only(onto) => Work::Upload { over: folder()?, opened, from_asker },
            5 if is_only([false, false, true, false, false]) => Work::Rename { name: a_name()? },
            6 if is_only(new) => Work::CreateFile { folder: folder()?, name: a_name()? },
            7 if is_only(new) => Work::CreateFolder { folder: folder()?, name: a_name()? },
            8 if is_only(plain) => Work::SetExecutable,
            9 if is_only(plain) => Work::ClearExecutable,
            10 if is_only([false, false, false, has_rwx, false]) && rwx <= RWX => {
                Work::SetPermissions(rwx)
            }
            11 if is_only([false, true, false, false, true]) && fits_in_a_job(&command) => {
                Work::Run { folder: folder()?, command }
            }
            _ => return Err(Malformed),
        })
    }
}
