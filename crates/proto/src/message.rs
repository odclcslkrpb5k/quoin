//! Everything that can be said.

use std::ffi::OsString;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

use base::{Choice, Details, Error, GitFolder, Info, Scan, Token};

use crate::{FRAME_MAX, PATH_MAX};

/// Who the server is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hello {
    pub version: u32,
    /// The git hash it was built from.
    pub build: String,
    /// What `/etc/machine-id` says; empty if nothing.
    pub machine: String,
    pub uid: u32,
    pub home: PathBuf,
}

/// What a job does with its sources, on the machine that is asked. `from_asker`: they are on the
/// asking one, which answers for them in this session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Work {
    Copy {
        into: PathBuf,
        from_asker: Option<u64>,
    },
    Move {
        into: PathBuf,
        from_asker: Option<u64>,
    },
    Trash,
    Delete,
    /// Replace the file `over`, if it is still as it was opened.
    Upload {
        over: PathBuf,
        opened: Token,
        from_asker: Option<u64>,
    },
    Rename {
        name: OsString,
    },
    CreateFile {
        folder: PathBuf,
        name: OsString,
    },
    CreateFolder {
        folder: PathBuf,
        name: OsString,
    },
    SetExecutable,
    ClearExecutable,
    /// Read, write and run, for each of the three.
    SetPermissions(u32),
    /// Run a command in `folder` and wait for it. [`fits_in_a_job`] says what can be sent.
    Run {
        folder: PathBuf,
        command: Vec<OsString>,
    },
}

/// The most arguments that a command to be run there may have.
const ARGUMENTS_MAX: usize = 4096;
/// All of them as sent: half a frame, which leaves enough for the rest.
const ARGUMENTS_BYTES_MAX: usize = FRAME_MAX / 2;

/// Can this command be sent? It has to name a program, and has limits to its length.
#[must_use]
pub fn fits_in_a_job(command: &[OsString]) -> bool {
    let sizes = command.iter().map(|word| word.as_bytes().len());
    let all = sizes.clone().fold(0_usize, |sum, size| sum.saturating_add(size).saturating_add(2));
    command.first().is_some_and(|program| !program.is_empty())
        && command.len() <= ARGUMENTS_MAX
        && sizes.max().is_some_and(|longest| longest <= PATH_MAX)
        && all <= ARGUMENTS_BYTES_MAX
}

/// What a job asks before it goes on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Question {
    /// `to` exists.
    Conflict {
        from: PathBuf,
        to: PathBuf,
        to_is_folder: bool,
    },
    Failed {
        path: PathBuf,
        error: Error,
    },
    /// There is no trash for it: delete it for good?
    Untrashable(PathBuf),
    /// It changed there since it was opened, or (`is_linked`) it has other names.
    Upload {
        path: PathBuf,
        is_linked: bool,
    },
}

/// One message on a channel. A long list comes as several.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    // The server's.
    Hello(Hello),
    /// Of a watched folder.
    Scan(Scan),
    /// Of a watched folder: `None` outside of a work tree. `more`: the names go on in the next one.
    Git {
        folder: Option<GitFolder>,
        more: bool,
    },
    Info(Info),
    Resolved(PathBuf),
    Pong,
    Question(Question),
    Progress {
        done: u64,
        total: u64,
        current: OsString,
    },
    /// Names that a job made.
    Created(Vec<OsString>),
    /// The new file of an upload, before `Done`.
    Uploaded(Token),
    /// A job is done.
    Done,

    // Answers, of either side.
    /// What was asked on this channel failed.
    Failed(Error),
    Listing {
        entries: Vec<(OsString, Details)>,
        is_last: bool,
    },
    Stated(Details),
    Data(Vec<u8>),
    /// The end of a file that was read. `was_read`: as it was then, meaningful if it is unchanged.
    End {
        has_changed: bool,
        was_read: Token,
    },
    Removed,

    // The window's.
    Watch(PathBuf),
    Unwatch,
    GetInfo(PathBuf),
    /// A path with its links resolved.
    Resolve(PathBuf),
    Ping,
    /// Opens the session that this channel names. `keeps_record`: of what is listed, so that
    /// `Remove` can tell what changed since.
    Session {
        keeps_record: bool,
    },
    /// Closes it.
    Forget,
    /// The next job's sources.
    Sources(Vec<PathBuf>),
    Job(Work),
    /// To a question. `for_all`: to every later one like it, too.
    Answer {
        choice: Choice,
        for_all: bool,
    },

    // Requests, of either side.
    List {
        session: u64,
        path: PathBuf,
    },
    Lstat {
        session: u64,
        path: PathBuf,
    },
    /// `credit`: the bytes that may be sent at first.
    Read {
        session: u64,
        path: PathBuf,
        credit: u32,
    },
    /// This many more may be sent.
    Credit(u32),
    /// Delete what was moved, where it is unchanged.
    Remove {
        session: u64,
        path: PathBuf,
    },
    /// Stop reading, or stop the job.
    Cancel,
}
