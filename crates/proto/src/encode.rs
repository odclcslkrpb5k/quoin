//! From messages to bytes.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use base::{
    Choice, Details, Entry, EntryKind, Error, GitFile, GitFolder, GitState, Info, NAME_MAX, Scan,
    Token, cut,
};

use crate::frame::Kind;
use crate::message::{Hello, Message, Question, Work, fits_in_a_job};
use crate::{BUILD_MAX, DATA_MAX, FRAME_MAX, HEADER, MACHINE_MAX, PATH_MAX, TEXT_MAX, USER_MAX};

/// It has a path, a name or a list that is longer than can be said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unsendable;

impl fmt::Display for Unsendable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("A name or a path is too long")
    }
}

impl std::error::Error for Unsendable {}

impl From<Unsendable> for Error {
    fn from(why: Unsendable) -> Self {
        Self::new(base::Kind::FilenameTooLong, why.to_string())
    }
}

/// The parts of a list in one frame: room for whatever comes before the list, too.
const LIST_MAX: usize = FRAME_MAX - 4096;
/// A file's details without its name and what a link says.
const DETAILS_SIZE: usize = 80;
/// An entry of a folder without its name.
const ENTRY_SIZE: usize = 20;

/// Appends `message` to `out`, as several frames if its list is long.
///
/// # Errors
/// `Unsendable`, and nothing is appended.
pub fn encode(out: &mut Vec<u8>, channel: u64, message: &Message) -> Result<(), Unsendable> {
    let mut w = Writer { start: out.len(), frame: out.len(), out, channel, is_sendable: true };
    w.message(message);
    w.end()
}

/// Appends a piece of a file, as [`Message::Data`] would, without a copy of it on the way.
///
/// # Errors
/// `Unsendable` if it is longer than [`DATA_MAX`], and nothing is appended.
pub fn encode_data(out: &mut Vec<u8>, channel: u64, data: &[u8]) -> Result<(), Unsendable> {
    let mut w = Writer { start: out.len(), frame: out.len(), out, channel, is_sendable: true };
    w.data(data);
    w.end()
}

/// As many of `items` as there is `room` for, as `size` measures them, and the rest.
fn split_to_fit<'a, T>(
    items: &'a [T],
    room: &mut usize,
    size: impl Fn(&T) -> usize,
) -> (&'a [T], &'a [T]) {
    let mut fits = |item: &&T| room.checked_sub(size(item)).map(|left| *room = left).is_some();
    let count = items.iter().take_while(|item| fits(item)).count();
    // Never past the end, so the default isn't used.
    items.split_at_checked(count).unwrap_or_default()
}

/// `items` in parts that fit in a frame each. At least one part, even of nothing.
fn parts<T>(mut items: &[T], size: impl Fn(&T) -> usize) -> Vec<&[T]> {
    let mut parts = Vec::new();
    loop {
        let (mut part, mut rest) = split_to_fit(items, &mut { LIST_MAX }, &size);
        if part.is_empty() {
            // Nothing is left, or something is too long, which its frame will find.
            (part, rest) = (items, &[]);
        }
        parts.push(part);
        if rest.is_empty() {
            return parts;
        }
        items = rest;
    }
}

/// The number of bytes of a string as it is sent.
fn size_of(string: &OsStr) -> usize {
    string.len().saturating_add(2)
}

fn size_of_entry(entry: &Entry) -> usize {
    size_of(&entry.name).saturating_add(ENTRY_SIZE)
}

/// Bits for what is there, the first the lowest.
fn bits<const N: usize>(flags: [bool; N]) -> u8 {
    flags.iter().rev().fold(0, |bits, &flag| (bits << 1) | u8::from(flag))
}

struct Writer<'a> {
    out: &'a mut Vec<u8>,
    /// Where the message starts, and where its present frame does.
    start: usize,
    frame: usize,
    channel: u64,
    is_sendable: bool,
}

impl Writer<'_> {
    fn end(self) -> Result<(), Unsendable> {
        if self.is_sendable {
            return Ok(());
        }
        self.out.truncate(self.start);
        Err(Unsendable)
    }

    fn put(&mut self, bytes: &[u8]) {
        self.out.extend_from_slice(bytes);
    }

    fn u8(&mut self, number: u8) {
        self.put(&[number]);
    }

    fn flag(&mut self, flag: bool) {
        self.u8(u8::from(flag));
    }

    fn u32(&mut self, number: u32) {
        self.put(&number.to_le_bytes());
    }

    fn u64(&mut self, number: u64) {
        self.put(&number.to_le_bytes());
    }

    fn i64(&mut self, number: i64) {
        self.put(&number.to_le_bytes());
    }

    fn count(&mut self, count: usize) {
        match u32::try_from(count) {
            Ok(count) => self.u32(count),
            Err(_) => self.is_sendable = false,
        }
    }

    /// Its length and it, without NUL: no name or path has one, but a `String` might.
    fn string(&mut self, string: &OsStr, max: usize) {
        let bytes = string.as_bytes();
        match u16::try_from(bytes.len()) {
            Ok(length) if bytes.len() <= max && !bytes.contains(&0) => {
                self.put(&length.to_le_bytes());
                self.put(bytes);
            }
            Ok(_) | Err(_) => self.is_sendable = false,
        }
    }

    fn path(&mut self, path: &Path) {
        self.string(path.as_os_str(), PATH_MAX);
    }

    fn name(&mut self, name: &OsStr) {
        self.string(name, NAME_MAX);
    }

    /// Something to be shown: as much of it as may be sent.
    fn text(&mut self, text: &str, max: usize) {
        let text = text.split('\0').next().unwrap_or_default();
        self.string(OsStr::new(cut(text, max)), max);
    }

    fn texts(&mut self, texts: [&Option<String>; 3]) {
        for text in texts.into_iter().flatten() {
            self.text(text, TEXT_MAX);
        }
    }

    /// One frame, with what `write` puts into it.
    fn frame(&mut self, kind: Kind, write: impl FnOnce(&mut Self)) {
        self.frame = self.out.len();
        self.u32(0); // its length, known at the end
        self.u8(kind.number());
        self.u64(self.channel);
        write(self);
        let length = self.out.len().saturating_sub(self.frame).saturating_sub(4);
        let place = self.out.get_mut(self.frame..).and_then(<[u8]>::first_chunk_mut);
        match (u32::try_from(length), place) {
            (Ok(sent), Some(place)) if (HEADER..=FRAME_MAX).contains(&length) => {
                *place = sent.to_le_bytes();
            }
            _ => self.is_sendable = false,
        }
    }

    fn message(&mut self, message: &Message) {
        match message {
            Message::Hello(hello) => self.frame(Kind::Hello, |w| w.hello(hello)),
            Message::Scan(scan) => self.scan(scan),
            Message::Git { folder, more } => self.git_folder(folder.as_ref(), *more),
            Message::Info(info) => self.frame(Kind::Info, |w| w.info(info)),
            Message::Resolved(path) => self.frame(Kind::Resolved, |w| w.path(path)),
            Message::Pong => self.frame(Kind::Pong, |_| ()),
            Message::Question(question) => self.frame(Kind::Question, |w| w.question(question)),
            Message::Progress { done, total, current } => self.frame(Kind::Progress, |w| {
                w.u64(*done);
                w.u64(*total);
                w.string(current, PATH_MAX);
            }),
            Message::Created(names) => self.list(Kind::Created, names, NAME_MAX),
            Message::Uploaded(token) => self.frame(Kind::Uploaded, |w| w.token(token)),
            Message::Done => self.frame(Kind::Done, |_| ()),
            Message::Failed(error) => self.frame(Kind::Failed, |w| w.error(error)),
            Message::Listing { entries, is_last } => self.listing(entries, *is_last),
            Message::Stated(details) => {
                self.frame(Kind::Stated, |w| w.details(OsStr::new(""), details));
            }
            Message::Data(data) => self.data(data),
            Message::End { has_changed, was_read } => self.frame(Kind::End, |w| {
                w.flag(*has_changed);
                w.token(was_read);
            }),
            Message::Removed => self.frame(Kind::Removed, |_| ()),
            Message::Watch(path) => self.frame(Kind::Watch, |w| w.path(path)),
            Message::Unwatch => self.frame(Kind::Unwatch, |_| ()),
            Message::GetInfo(path) => self.frame(Kind::GetInfo, |w| w.path(path)),
            Message::Resolve(path) => self.frame(Kind::Resolve, |w| w.path(path)),
            Message::Ping => self.frame(Kind::Ping, |_| ()),
            Message::Session { keeps_record } => {
                self.frame(Kind::Session, |w| w.flag(*keeps_record));
            }
            Message::Forget => self.frame(Kind::Forget, |_| ()),
            Message::Sources(paths) => self.list(Kind::Sources, paths, PATH_MAX),
            Message::Job(work) => self.frame(Kind::Job, |w| w.job(work)),
            Message::Answer { choice, for_all } => self.frame(Kind::Answer, |w| {
                w.u8(match choice {
                    Choice::Replace => 0,
                    Choice::Skip => 1,
                    Choice::KeepBoth => 2,
                    Choice::Cancel => 3,
                });
                w.flag(*for_all);
            }),
            Message::List { session, path } => self.request(Kind::List, *session, path),
            Message::Lstat { session, path } => self.request(Kind::Lstat, *session, path),
            Message::Read { session, path, credit } => self.frame(Kind::Read, |w| {
                w.u64(*session);
                w.path(path);
                w.u32(*credit);
            }),
            Message::Credit(bytes) => self.frame(Kind::Credit, |w| w.u32(*bytes)),
            Message::Remove { session, path } => self.request(Kind::Remove, *session, path),
            Message::Cancel => self.frame(Kind::Cancel, |_| ()),
        }
    }

    fn request(&mut self, kind: Kind, session: u64, path: &Path) {
        self.frame(kind, |w| {
            w.u64(session);
            w.path(path);
        });
    }

    fn data(&mut self, data: &[u8]) {
        if data.len() > DATA_MAX {
            self.is_sendable = false;
            return;
        }
        self.frame(Kind::Data, |w| w.put(data));
    }

    /// Names or paths. Nothing at all for none.
    fn list<T: AsRef<OsStr>>(&mut self, kind: Kind, items: &[T], max: usize) {
        for part in parts(items, |item| size_of(item.as_ref())) {
            if !part.is_empty() {
                self.frame(kind, |w| {
                    w.count(part.len());
                    for item in part {
                        w.string(item.as_ref(), max);
                    }
                });
            }
        }
    }

    fn hello(&mut self, hello: &Hello) {
        self.u32(hello.version);
        self.string(OsStr::new(&hello.build), BUILD_MAX);
        self.string(OsStr::new(&hello.machine), MACHINE_MAX);
        self.u32(hello.uid);
        self.path(&hello.home);
    }

    fn error(&mut self, error: &Error) {
        self.u32(error.kind.code());
        self.text(&error.text, TEXT_MAX);
    }

    fn token(&mut self, token: &Token) {
        for number in [token.dev, token.ino, token.size, token.nlink] {
            self.u64(number);
        }
        self.i64(token.mtime_ns);
        self.i64(token.ctime_ns);
    }

    fn details(&mut self, name: &OsStr, of: &Details) {
        self.name(name);
        for number in [of.mode, of.uid, of.gid] {
            self.u32(number);
        }
        for number in [of.nlink, of.size, of.dev, of.ino, of.rdev] {
            self.u64(number);
        }
        for time in [of.atime_ns, of.mtime_ns, of.ctime_ns] {
            self.i64(time);
        }
        self.string(of.target.as_deref().unwrap_or_default(), PATH_MAX);
    }

    fn listing(&mut self, entries: &[(OsString, Details)], is_last: bool) {
        let size = |(name, of): &(OsString, Details)| {
            let target = size_of(of.target.as_deref().unwrap_or_default());
            size_of(name).saturating_add(target).saturating_add(DETAILS_SIZE)
        };
        let mut parts = parts(entries, size).into_iter().peekable();
        while let Some(part) = parts.next() {
            let is_last = is_last && parts.peek().is_none();
            self.frame(Kind::Listing, |w| {
                w.flag(is_last);
                w.count(part.len());
                for (name, of) in part {
                    w.details(name, of);
                }
            });
        }
    }

    fn scan(&mut self, scan: &Scan) {
        match scan {
            Scan::Chunk { is_first, is_last, is_live, free, entries } => {
                let mut parts = parts(entries, size_of_entry).into_iter().peekable();
                let mut is_first = *is_first;
                while let Some(part) = parts.next() {
                    // The first part starts the snapshot, and the last one ends it.
                    let is_end = parts.peek().is_none();
                    let flags = [is_first, *is_last && is_end, *is_live];
                    self.scan_part(0, flags, free.filter(|_| is_end), 0, &[], part);
                    is_first = false;
                }
            }
            Scan::Change { free, removed, entries } => {
                let (mut removed, mut entries) = (removed.as_slice(), entries.as_slice());
                loop {
                    // What is gone first, as it is also applied: a name may be in both. Together if
                    // they fit, so that a new name replaces the old one at once.
                    let mut room = LIST_MAX;
                    let (gone, more_gone) = split_to_fit(removed, &mut room, |name| size_of(name));
                    let mut new: &[Entry] = &[];
                    if more_gone.is_empty() {
                        (new, entries) = split_to_fit(entries, &mut room, size_of_entry);
                    }
                    removed = more_gone;
                    let is_end = removed.is_empty() && entries.is_empty();
                    self.scan_part(1, [false; 3], free.filter(|_| is_end), 0, gone, new);
                    if is_end {
                        break;
                    }
                    if gone.is_empty() && new.is_empty() {
                        self.is_sendable = false; // one that no frame has room for
                        break;
                    }
                }
            }
            Scan::Failed(errno) => self.scan_part(2, [false; 3], None, *errno, &[], &[]),
            Scan::Gone => self.scan_part(3, [false; 3], None, 0, &[], &[]),
        }
    }

    fn scan_part(
        &mut self,
        kind: u8,
        [is_first, is_last, is_live]: [bool; 3],
        free: Option<u64>,
        errno: u16,
        removed: &[OsString],
        entries: &[Entry],
    ) {
        self.frame(Kind::Scan, |w| {
            w.u8(kind);
            w.u8(bits([is_first, is_last, is_live, free.is_some()]));
            w.u64(free.unwrap_or_default());
            w.u32(u32::from(errno));
            w.count(removed.len());
            for name in removed {
                w.name(name);
            }
            w.count(entries.len());
            for entry in entries {
                w.entry(entry);
            }
        });
    }

    fn entry(&mut self, entry: &Entry) {
        self.name(&entry.name);
        self.u8(match entry.kind {
            EntryKind::File => 0,
            EntryKind::Folder => 1,
            EntryKind::CharDevice => 2,
            EntryKind::BlockDevice => 3,
            EntryKind::Pipe => 4,
            EntryKind::Socket => 5,
            EntryKind::BrokenLink => 6,
        });
        self.u8(bits([entry.is_link, entry.is_unreadable, entry.is_executable]));
        self.u64(entry.size);
        self.i64(entry.mtime_ns);
    }

    fn git_state(&mut self, state: GitState) {
        self.u8(match state {
            GitState::None => 0,
            GitState::Ignored => 1,
            GitState::Untracked => 2,
            GitState::Added => 3,
            GitState::Staged => 4,
            GitState::Modified => 5,
            GitState::Conflict => 6,
        });
    }

    fn git_folder(&mut self, folder: Option<&GitFolder>, more: bool) {
        let Some(folder) = folder else {
            self.frame(Kind::Git, |w| {
                w.u8(0);
                w.git_state(GitState::None);
                w.count(0);
            });
            return;
        };
        let mut parts = parts(&folder.names, |(name, _)| size_of(name).saturating_add(1))
            .into_iter()
            .peekable();
        while let Some(part) = parts.next() {
            let more = more || parts.peek().is_some();
            let GitFolder { error, summary, upstream, others, names: _ } = folder;
            let [has_error, has_summary, has_upstream] =
                [error, summary, upstream].map(Option::is_some);
            self.frame(Kind::Git, |w| {
                w.u8(bits([has_error, false, true, has_summary, has_upstream, more]));
                w.git_state(*others);
                w.texts([error, summary, upstream]);
                w.count(part.len());
                for (name, state) in part {
                    w.name(name);
                    w.git_state(*state);
                }
            });
        }
    }

    fn git_file(&mut self, git: &GitFile) {
        match git {
            GitFile::Failed(why) => {
                self.u8(bits([true, false]));
                self.text(why, TEXT_MAX);
            }
            GitFile::Known { state, branch, commit } => {
                self.u8(bits([false, commit.is_some()]));
                self.git_state(*state);
                self.text(branch, TEXT_MAX);
                if let Some(commit) = commit {
                    self.text(&commit.hash, TEXT_MAX);
                    self.text(&commit.author, TEXT_MAX);
                    self.i64(commit.time.clamp(0, crate::COMMIT_TIME_MAX));
                    self.text(&commit.subject, TEXT_MAX);
                }
            }
        }
    }

    fn info(&mut self, info: &Info) {
        let is_link = info.link.is_some();
        self.u8(bits([
            is_link,
            info.dangling,
            info.btime_ns.is_some(),
            info.owner.is_some(),
            info.group.is_some(),
            is_link,
            info.git.is_some(),
        ]));
        self.u32(info.mode);
        self.u64(info.size);
        self.u32(info.uid);
        self.u32(info.gid);
        for time in [info.atime_ns, info.mtime_ns, info.ctime_ns] {
            self.i64(time);
        }
        self.i64(info.btime_ns.unwrap_or_default());
        for name in [&info.owner, &info.group].into_iter().flatten() {
            self.text(name, USER_MAX);
        }
        if let Some(target) = &info.link {
            self.string(target, PATH_MAX);
        }
        if let Some(git) = &info.git {
            self.git_file(git);
        }
    }

    fn question(&mut self, question: &Question) {
        match question {
            Question::Conflict { from, to, to_is_folder } => {
                self.u8(0);
                self.flag(*to_is_folder);
                self.path(from);
                self.path(to);
            }
            Question::Failed { path, error } => {
                self.u8(1);
                self.flag(false);
                self.path(path);
                self.error(error);
            }
            Question::Untrashable(path) => {
                self.u8(2);
                self.flag(false);
                self.path(path);
            }
            Question::Upload { path, is_linked } => {
                self.u8(3);
                self.flag(*is_linked);
                self.path(path);
            }
        }
    }

    fn job(&mut self, work: &Work) {
        let none = OsStr::new("");
        let no_token = Token::default();
        let mut parts = JobParts {
            kind: 0,
            from_asker: None,
            target: none,
            opened: &no_token,
            name: none,
            rwx: 0,
            command: &[],
        };
        match work {
            Work::Copy { into, from_asker } => {
                (parts.target, parts.from_asker) = (into.as_os_str(), *from_asker);
            }
            Work::Move { into, from_asker } => {
                (parts.kind, parts.target, parts.from_asker) = (1, into.as_os_str(), *from_asker);
            }
            Work::Trash => parts.kind = 2,
            Work::Delete => parts.kind = 3,
            Work::Upload { over, opened, from_asker } => {
                (parts.kind, parts.target, parts.from_asker) = (4, over.as_os_str(), *from_asker);
                parts.opened = opened;
            }
            Work::Rename { name } => (parts.kind, parts.name) = (5, name),
            Work::CreateFile { folder, name } => {
                (parts.kind, parts.target, parts.name) = (6, folder.as_os_str(), name);
            }
            Work::CreateFolder { folder, name } => {
                (parts.kind, parts.target, parts.name) = (7, folder.as_os_str(), name);
            }
            Work::SetExecutable => parts.kind = 8,
            Work::ClearExecutable => parts.kind = 9,
            Work::SetPermissions(rwx) => (parts.kind, parts.rwx) = (10, *rwx),
            Work::Run { folder, command } => {
                self.is_sendable &= fits_in_a_job(command);
                (parts.kind, parts.target, parts.command) = (11, folder.as_os_str(), command);
            }
        }
        self.job_parts(&parts);
    }

    fn job_parts(&mut self, parts: &JobParts<'_>) {
        self.u8(parts.kind);
        self.flag(parts.from_asker.is_some());
        self.u64(parts.from_asker.unwrap_or_default());
        self.string(parts.target, PATH_MAX);
        self.token(parts.opened);
        self.name(parts.name);
        self.u32(parts.rwx);
        match u16::try_from(parts.command.len()) {
            Ok(count) => self.put(&count.to_le_bytes()),
            Err(_) => self.is_sendable = false,
        }
        for word in parts.command {
            self.string(word, PATH_MAX);
        }
    }
}

/// A job as it is sent: every kind of it has the same parts, most of them empty.
struct JobParts<'a> {
    kind: u8,
    from_asker: Option<u64>,
    target: &'a OsStr,
    opened: &'a Token,
    name: &'a OsStr,
    rwx: u32,
    command: &'a [OsString],
}
