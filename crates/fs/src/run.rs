//! Running an operation on several files: the questions, the progress, and the way to stop.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use base::{Choice, Details, Error, Kind, Listed};
use rustix::fs::CWD;

use crate::trash::Home;
use crate::{DEPTH_MAX, Source, sys};

/// What to do after something failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Skip,
    Cancel,
}

/// Who is asked, and told how it is going. All of it on the thread that does the work.
pub trait Hooks {
    /// `to` exists. `true` with the choice: the same for every later one.
    fn conflict(&mut self, from: &Path, to: &Path, to_is_folder: bool) -> (Choice, bool);
    /// Something failed for `path`.
    fn error(&mut self, path: &Path, error: &Error) -> Answer;
    /// There is no trash for `path`: delete it for good instead?
    fn untrashable(&mut self, path: &Path) -> bool;
    fn progress(&mut self, done: u64, total: u64, current: &Path);
    fn is_cancelled(&mut self) -> bool;
    /// Uploading: the file there changed since it was opened, or (`linked`) has other names, from
    /// which replacing it would separate it.
    fn upload_conflict(&mut self, target: &Path, linked: bool) -> Choice;
}

/// What to do with the files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Job<'a> {
    Copy { into: &'a Path },
    Move { into: &'a Path },
    Trash,
    Delete,
}

/// For tests: what can't be arranged on one machine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Trial {
    /// Moves act as if the destination were on another disk.
    pub other_disk: bool,
    /// Making a copy durable fails.
    pub flush_fails: bool,
    /// The filesystem doesn't know `RENAME_NOREPLACE`, like NFS.
    pub plain_rename: bool,
}

/// What an operation needs to know of its surroundings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// Whose trash.
    pub home: Home,
    pub trial: Trial,
}

/// How it went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// Names made in the destination, to be selected there.
    pub created: Vec<OsString>,
    /// How often a copy was made durable, for tests.
    pub flushes: u32,
    /// An error only when it was cancelled or couldn't start: what fails for one file goes to
    /// [`Hooks::error`].
    pub result: Result<(), Error>,
}

/// The whole operation stops: the user cancelled it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stop;

/// `Err` stops everything.
pub(crate) type Flow<T = ()> = Result<T, Stop>;

/// An operation under way.
pub(crate) struct Run<'a> {
    pub(crate) source: &'a mut dyn Source,
    pub(crate) hooks: &'a mut dyn Hooks,
    pub(crate) settings: &'a Settings,
    /// "Apply to all" was chosen, with this.
    pub(crate) for_all: Option<Choice>,
    /// Something in the current item was skipped, or failed: a move must keep the original.
    pub(crate) incomplete: bool,
    pub(crate) done: u64,
    total: u64,
    /// Device and inode of a file with other names, and where its first copy is.
    pub(crate) links: HashMap<(u64, u64), (PathBuf, Details)>,
    /// Device and inode of the folders made: what is in them is no source.
    pub(crate) made: HashSet<(u64, u64)>,
    /// During a move between disks: what was copied, as it was listed.
    pub(crate) copied: Option<HashMap<PathBuf, Listed>>,
    pub(crate) flushes: u32,
    /// For reading and writing; empty until it is needed.
    pub(crate) buffer: Vec<u8>,
}

impl<'a> Run<'a> {
    pub(crate) fn new(
        source: &'a mut dyn Source,
        hooks: &'a mut dyn Hooks,
        settings: &'a Settings,
    ) -> Self {
        Self {
            source,
            hooks,
            settings,
            for_all: None,
            incomplete: false,
            done: 0,
            total: 0,
            links: HashMap::new(),
            made: HashSet::new(),
            copied: None,
            flushes: 0,
            buffer: Vec::new(),
        }
    }

    /// Stops if the user cancelled.
    pub(crate) fn check(&mut self) -> Flow {
        if self.hooks.is_cancelled() { Err(Stop) } else { Ok(()) }
    }

    pub(crate) fn expect(&mut self, more: u64) {
        self.total = self.total.saturating_add(more);
    }

    pub(crate) fn progress(&mut self, more: u64, current: &Path) {
        self.done = self.done.saturating_add(more);
        self.hooks.progress(self.done, self.total, current);
    }

    /// Tells the user that something failed for `path`; carries on without it, or stops.
    pub(crate) fn failed(&mut self, path: &Path, what: &str, why: Error) -> Flow {
        self.failed_with(path, &why.during(&format!("{what} {}", path.display())))
    }

    pub(crate) fn failed_with(&mut self, path: &Path, why: &Error) -> Flow {
        self.incomplete = true;
        match self.hooks.error(path, why) {
            Answer::Skip => Ok(()),
            Answer::Cancel => Err(Stop),
        }
    }

    pub(crate) fn too_deep(&mut self, path: &Path) -> Flow {
        self.failed_with(path, &too_deep())
    }

    /// Asks about a name that is taken, unless there is an answer for all. Never gives `Cancel`.
    pub(crate) fn ask(&mut self, from: &Path, to: &Path, to_is_folder: bool) -> Flow<Choice> {
        if let Some(choice) = self.for_all {
            return Ok(choice);
        }
        let (choice, for_all) = self.hooks.conflict(from, to, to_is_folder);
        if choice == Choice::Cancel {
            return Err(Stop);
        }
        self.for_all = for_all.then_some(choice);
        Ok(choice)
    }

    /// Adds up the work, for the progress: bytes of files, or how many things there are. What can't
    /// be read is left out here, and reported when its turn comes.
    fn measure(&mut self, path: &Path, known: Option<Details>, bytes: bool, depth: u32) -> Flow {
        self.check()?;
        let Some(details) = known.or_else(|| self.source.details(path).ok()) else {
            return Ok(());
        };
        self.expect(if bytes { details.bytes() } else { 1 });
        if !details.is_folder() || depth >= DEPTH_MAX {
            return Ok(());
        }
        for item in self.source.list(path).unwrap_or_default() {
            self.measure(&path.join(&item.name), item.details, bytes, depth.saturating_add(1))?;
        }
        Ok(())
    }

    fn all(&mut self, job: Job<'_>, sources: &[PathBuf], created: &mut Vec<OsString>) -> Flow {
        let bytes = matches!(job, Job::Copy { .. } | Job::Move { .. });
        for path in sources {
            self.measure(path, None, bytes, 0)?;
        }
        self.progress(0, Path::new(""));
        for path in sources {
            self.check()?;
            self.incomplete = false;
            let (_, name) = sys::split(path);
            let made = match job {
                Job::Copy { into } => self.copy_into(path, into, name, 0, None)?,
                Job::Move { into } if self.source.is_local() => {
                    self.move_into(path, into, name, 0)?
                }
                Job::Move { into } => self.move_from(path, into, name)?,
                Job::Trash => self.trash(path).map(|()| None)?,
                Job::Delete => self.delete(path).map(|()| None)?,
            };
            created.extend(made);
        }
        self.check()
    }
}

pub(crate) fn too_deep() -> Error {
    Error::new(Kind::Failed, "Folder structure is too deep")
}

/// Is `inner` the same folder as `outer`, or inside it? By what the folders are, since one can be found
/// under several paths.
fn is_within(inner: &Path, outer: &Path) -> bool {
    let (Ok(inner), Ok(outer)) = (std::fs::canonicalize(inner), sys::state(outer)) else {
        return false;
    };
    inner.ancestors().any(|folder| sys::state(folder).is_ok_and(|one| one.is_same_file(&outer)))
}

pub(crate) fn inside_itself(path: &Path) -> Error {
    let text = format!("Can't put \"{}\" inside itself", path.display());
    Error::new(Kind::InvalidArgument, text)
}

/// What makes it pointless to begin.
fn refusal(source: &dyn Source, job: Job<'_>, sources: &[PathBuf]) -> Option<Error> {
    let into = match job {
        Job::Copy { into } | Job::Move { into } => into,
        Job::Trash | Job::Delete if source.is_local() => return None,
        Job::Trash | Job::Delete => {
            let text = "Only copying and moving from another machine are possible";
            return Some(Error::new(Kind::NotSupported, text));
        }
    };
    if !into.is_dir() {
        return Some(Error::new(Kind::NotDirectory, "Destination is not a folder"));
    }
    if !source.is_local() {
        return None;
    }
    let is_folder = |path: &Path| sys::state_at(CWD, path).is_ok_and(|details| details.is_folder());
    let itself = sources.iter().find(|path| is_folder(path) && is_within(into, path))?;
    Some(inside_itself(itself))
}

/// Does `job` with `sources`, whole paths of the machine that `source` is.
pub fn run(
    source: &mut dyn Source,
    job: Job<'_>,
    sources: &[PathBuf],
    hooks: &mut dyn Hooks,
    settings: &Settings,
) -> Outcome {
    let mut created = Vec::new();
    if let Some(why) = refusal(source, job, sources) {
        return Outcome { created, flushes: 0, result: Err(why) };
    }
    let mut run = Run::new(source, hooks, settings);
    let result = run.all(job, sources, &mut created).map_err(|Stop| Error::cancelled());
    Outcome { created, flushes: run.flushes, result }
}

/// The name that `choice` gives to what is to be called `name` in `folder`.
pub(crate) fn chosen_name(choice: Choice, folder: &Path, name: &OsStr) -> OsString {
    match choice {
        Choice::KeepBoth => crate::free_name(folder, name),
        Choice::Replace | Choice::Skip | Choice::Cancel => name.to_owned(),
    }
}
