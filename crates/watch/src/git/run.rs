//! Running git.

use std::ffi::{OsStr, OsString};
use std::os::fd::AsFd;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use base::{Error, GitCommit, GitFile, GitState, Kind, to_shown};
use programs::{Limits, Output, capture};

use super::filters::{QUESTION, Settings, defused};
use super::place::{Place, clean, find};
use super::status::Status;

/// The most output that is read: more changes than this aren't worth showing.
const OUTPUT_MAX: usize = 64 << 20;
/// How long the status of a work tree may take.
pub(super) const STATUS_TIME: Duration = Duration::from_secs(15);
/// And each question about one file, for Properties.
const FILE_TIME: Duration = Duration::from_secs(5);
/// The latest time of a commit, in seconds: the end of the year 9999.
const COMMIT_TIME_MAX: i64 = 253_402_300_799;

/// How long to wait for git, and for what else.
#[derive(Clone, Copy)]
struct Limit<'a> {
    time: Duration,
    stop: Option<&'a dyn AsFd>,
}

/// The `git` program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Git {
    program: OsString,
}

impl Default for Git {
    fn default() -> Self {
        Self::at("git")
    }
}

/// The line in which git says why it gives up, whatever hints follow. Otherwise the last one.
fn reason(output: &Output) -> String {
    let fatal = output.said.rsplit(|&byte| byte == b'\n').find(|line| line.starts_with(b"fatal: "));
    fatal.map_or_else(|| output.last_line(), to_shown)
}

/// What git printed, or why it failed.
fn succeeded(output: Output) -> Result<Vec<u8>, Error> {
    if output.status.success() {
        return Ok(output.out);
    }
    let why = reason(&output);
    let colon = if why.is_empty() { "" } else { ": " };
    Err(Error::new(Kind::Failed, format!("git failed{colon}{why}")))
}

impl Git {
    /// Another program than the `git` in `PATH`, for tests.
    #[must_use]
    pub fn at(program: impl Into<OsString>) -> Self {
        Self { program: program.into() }
    }

    /// Runs git in `top`, to answer without writing, asking or running anything.
    fn run(
        &self,
        top: &Path,
        arguments: &[&str],
        only: &OsStr,
        settings: Settings,
        limit: Limit<'_>,
    ) -> Result<Output, Error> {
        let mut command = Command::new(&self.program);
        command.current_dir(top).arg("--no-optional-locks");
        // A repository could name a program to be run as its file system monitor.
        command.args(["-c", "core.fsmonitor=false", "-c", "log.showSignature=false"]);
        command.args(arguments);
        if !only.is_empty() {
            let mut path = OsString::from(":(literal)");
            path.push(only);
            command.arg("--").arg(path);
        }
        // A GIT_DIR from outside would lead it elsewhere.
        let names = std::env::vars_os().map(|(name, _)| name);
        for name in names.filter(|name| name.as_encoded_bytes().starts_with(b"GIT_")) {
            command.env_remove(name);
        }
        command.env("GIT_OPTIONAL_LOCKS", "0").env("GIT_TERMINAL_PROMPT", "0");
        // A repository that says it is incomplete could have the rest fetched, by a program it names. An
        // older git knows only the second of these.
        command.env("GIT_NO_LAZY_FETCH", "1").env("GIT_ALLOW_PROTOCOL", "");
        // By the environment, since a name may have a `=` in it.
        command.env("GIT_CONFIG_COUNT", settings.len().to_string());
        for (number, (name, value)) in settings.into_iter().enumerate() {
            command.env(format!("GIT_CONFIG_KEY_{number}"), name);
            command.env(format!("GIT_CONFIG_VALUE_{number}"), value);
        }
        let limits = Limits { time: limit.time, bytes: OUTPUT_MAX };
        capture(&mut command, limits, limit.stop).map_err(|mut why| {
            if why.kind == Kind::NoSpace {
                "Too many changes to show".clone_into(&mut why.text);
            }
            why
        })
    }

    fn ask(
        &self,
        top: &Path,
        arguments: &[&str],
        only: &OsStr,
        settings: Settings,
        limit: Limit<'_>,
    ) -> Result<Vec<u8>, Error> {
        succeeded(self.run(top, arguments, only, settings, limit)?)
    }

    /// What keeps `git status` from running the filters that the repository names.
    fn without_filters(&self, top: &Path, limit: Limit<'_>) -> Result<Settings, Error> {
        let output = self.run(top, &QUESTION, OsStr::new(""), Settings::new(), limit)?;
        // Without any filter git says nothing, and ends with 1.
        if output.status.code() == Some(1) && output.out.is_empty() {
            return Ok(Settings::new());
        }
        let unknown = || Error::new(Kind::InvalidData, "Unexpected git output: filters");
        defused(&succeeded(output)?).ok_or_else(unknown)
    }

    /// What `git status` says of the work tree `top`, for [`Status::read`]; or only of one path in it,
    /// if `only` isn't empty.
    ///
    /// # Errors
    /// `NotFound` without git, `Cancelled` when `stop` became readable, `TimedOut`, `NoSpace`, and
    /// `Failed` with what git said.
    pub fn status(
        &self,
        top: &Path,
        only: &OsStr,
        time: Duration,
        stop: Option<&dyn AsFd>,
    ) -> Result<Vec<u8>, Error> {
        let arguments = [
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            "--untracked-files=normal",
            "--ignored=traditional",
            // Not into them: each has settings of its own, with filters of its own.
            "--ignore-submodules=dirty",
        ];
        let limit = Limit { time, stop };
        let settings = self.without_filters(top, limit)?;
        self.ask(top, &arguments, only, settings, limit)
    }

    /// The last commit that changed `path`, which is from `top`; `None` if there is none.
    ///
    /// # Errors
    /// As for [`Self::status`].
    pub fn last_commit(&self, top: &Path, path: &OsStr) -> Result<Option<GitCommit>, Error> {
        let limit = Limit { time: FILE_TIME, stop: None };
        let arguments = ["log", "-1", "--format=%h%x00%an%x00%at%x00%s"];
        let output = self.ask(top, &arguments, path, Settings::new(), limit)?;
        if output.is_empty() {
            return Ok(None);
        }
        let mut fields = output.split(|&byte| byte == 0);
        let (Some(hash), Some(author), Some(time), Some(subject)) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            return Err(Error::new(Kind::InvalidData, "Unexpected git output: log"));
        };
        let time = str::from_utf8(time).ok().and_then(|time| time.parse().ok());
        let Some(time) = time.filter(|time| (0..=COMMIT_TIME_MAX).contains(time)) else {
            return Err(Error::new(Kind::InvalidData, "Unexpected git output: commit time"));
        };
        let subject = to_shown(subject.trim_ascii_end());
        Ok(Some(GitCommit { hash: to_shown(hash), author: to_shown(author), time, subject }))
    }

    /// What Properties shows of a file or folder, by its whole path. `None` outside of a work tree, and
    /// without git.
    #[must_use]
    pub fn of_file(&self, path: &Path, is_folder: bool) -> Option<GitFile> {
        let path = clean(Path::new("/"), path);
        let Place { top, .. } = find(if is_folder { &path } else { path.parent()? })?;
        let path = path.strip_prefix(&top).ok()?.as_os_str();
        let known = || -> Result<GitFile, Error> {
            let output = self.status(&top, path, FILE_TIME, None)?;
            let status = Status::read(&output)?;
            let state = status.of(path);
            // What git doesn't keep has no commit.
            let is_kept = !matches!(state, GitState::Untracked | GitState::Ignored);
            let commit =
                if is_kept && status.has_commit() { self.last_commit(&top, path)? } else { None };
            Ok(GitFile::Known { state, branch: status.branch(), commit })
        };
        match known() {
            Ok(known) => Some(known),
            Err(why) if why.kind == Kind::NotFound => None,
            Err(why) => Some(GitFile::Failed(why.text)),
        }
    }
}
