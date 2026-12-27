//! Work on files, wherever they are: each job has a thread of its own, reports what it does, asks
//! where it needs an answer, and goes on when the window that began it is closed.
//!
//! Where the files are decides who does it. This machine works on its own, and copies to itself; the
//! other one works on its own, and copies to itself, reading what it needs from here. From one other
//! machine to another, the second reads through here, and nothing is stored here on the way.

use std::ffi::OsString;
use std::fs::File;
use std::io::Write as _;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use base::{Choice, Error, Kind, Token, Type, check_name, lock};
use fs::{Answer, Hooks, Job as Operation, Local, NewItem, Settings, Source};
use logic::{Host, Place};
use proto::{DATA_MAX, Question, Work, fits_in_a_job};

use crate::connection::{Connection, Met, State};
use crate::download::download;
use crate::machines::Machines;
use crate::system;

/// The least time between two reports of progress.
const PROGRESS_EVERY: Duration = Duration::from_millis(50);
/// How often it is looked at whether a machine has answered: its first answer takes longer than that.
const LOOK_EVERY: Duration = Duration::from_millis(10);
/// A job goes as deep into folders as [`fs::DEPTH_MAX`] allows, and the usual 2 MiB are little for it.
const STACK: usize = 16 << 20;
/// Folders for what is pasted, tried before giving up. Their names are numbers in order, and only a
/// Quoin that was killed leaves any.
const STAGES_MAX: u32 = 10_000;

/// What a new file is made of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pasted {
    Bytes(Arc<[u8]>),
    /// To be downloaded.
    Url(String),
}

/// What to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Task {
    Copy {
        what: Vec<Place>,
        into: Place,
    },
    Move {
        what: Vec<Place>,
        into: Place,
    },
    Trash(Vec<Place>),
    Delete(Vec<Place>),
    Rename {
        what: Place,
        name: OsString,
    },
    Create {
        folder: Place,
        name: OsString,
        item: NewItem,
    },
    SetExecutable {
        what: Vec<Place>,
        executable: bool,
    },
    /// Read, write and run, for each of the three.
    SetPermissions {
        what: Place,
        rwx: u32,
    },
    /// Files of another machine, each into a folder of this one, under its own name.
    Fetch(Vec<(Place, PathBuf)>),
    /// An edited file of this machine over the one it came from, if that is still as it was `opened`.
    Upload {
        from: PathBuf,
        over: Place,
        opened: Token,
    },
    /// Programs with their arguments, one after another, on the machine that `folder` is on.
    Run {
        folder: Place,
        what: Vec<Place>,
        commands: Vec<Vec<OsString>>,
    },
    /// A new file.
    Save {
        what: Pasted,
        name: OsString,
        into: Place,
    },
}

/// A file that a [`Task::Fetch`] brought.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fetched {
    /// Which of the task's files.
    pub index: usize,
    /// Where it is now.
    pub here: PathBuf,
    /// Where it came from, links followed.
    pub there: Place,
    /// As it was when it was read.
    pub was_read: Token,
    /// Who answered as that machine. None if the connection has ended since.
    pub met: Option<Arc<Met>>,
}

/// What a job did, also one that failed in the end.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Done {
    /// The names that it made where it put things.
    pub created: Vec<OsString>,
    pub fetched: Vec<Fetched>,
    /// The new state of the file of a [`Task::Upload`], if it was written.
    pub uploaded: Option<Token>,
}

/// What a job says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Report {
    /// `total` is 0 while it isn't known.
    Progress { done: u64, total: u64, current: OsString },
    /// It waits for [`Job::answer`].
    Question(Question),
    /// The last there is.
    Finished(Done, Result<(), Error>),
}

/// What jobs need to know.
#[derive(Clone, Debug)]
pub struct Tools {
    pub machines: Arc<Machines>,
    pub settings: Settings,
    /// Where Quoin may keep what is only for a while.
    pub cache: PathBuf,
}

/// The user's side of a job.
#[derive(Debug, Default)]
struct Control {
    is_cancelled: AtomicBool,
    answer: Mutex<Option<(Choice, bool)>>,
    has_news: Condvar,
}

impl Control {
    fn is_cancelled(&self) -> bool {
        self.is_cancelled.load(Ordering::Acquire)
    }
}

/// A job that was started. It goes on when this is dropped.
#[derive(Clone, Debug)]
pub struct Job(Arc<Control>);

impl Job {
    /// Starts on `task`. `tell` hears of it on the job's thread.
    pub fn start(tools: &Tools, task: Task, tell: impl Fn(Report) + Send + Sync + 'static) -> Self {
        let control = Arc::new(Control::default());
        let tell: Arc<dyn Fn(Report) + Send + Sync> = Arc::new(tell);
        let worker = Worker {
            tools: tools.clone(),
            control: Arc::clone(&control),
            tell: Arc::clone(&tell),
            told: None,
            is_over: false,
        };
        let thread = thread::Builder::new().name("job".to_owned()).stack_size(STACK);
        // Without a thread, the worker is dropped, and so says that it failed.
        drop(thread.spawn(move || worker.run(task)));
        Self(control)
    }

    /// Answers its question. `for_all`: every later one like it, too.
    pub fn answer(&self, choice: Choice, for_all: bool) {
        *lock(&self.0.answer) = Some((choice, for_all));
        self.0.has_news.notify_all();
    }

    pub fn cancel(&self) {
        let answer = lock(&self.0.answer); // so that nobody is just about to wait
        self.0.is_cancelled.store(true, Ordering::Release);
        drop(answer);
        self.0.has_news.notify_all();
    }
}

/// Files of one machine, by their paths there.
enum Side {
    Here(Vec<PathBuf>),
    There(Host, Vec<PathBuf>),
}

/// The path of `place` on its own machine: only for what says which one that is.
pub(crate) fn path_there(place: &Place) -> PathBuf {
    std::ffi::OsStr::from_bytes(place.path_there()).into()
}

impl Side {
    /// None if they are on several machines, or there are none.
    fn of<'a>(places: impl IntoIterator<Item = &'a Place>) -> Option<Self> {
        let mut places = places.into_iter().peekable();
        let host = places.peek()?.host().cloned();
        let paths: Option<_> = places
            .map(|place| (place.host() == host.as_ref()).then(|| path_there(place)))
            .collect();
        Some(match host {
            None => Self::Here(paths?),
            Some(host) => Self::There(host, paths?),
        })
    }
}

/// Can all of these be copied or moved at once? Only from one machine.
#[must_use]
pub fn are_on_one_machine(places: &[Place]) -> bool {
    Side::of(places).is_some()
}

fn unsupported(text: &str) -> Error {
    Error::new(Kind::NotSupported, text)
}

fn one_at_a_time() -> Error {
    unsupported("Only for files on one machine at a time")
}

/// What the machine calls itself; `None` if nothing.
fn machine_of(connection: &Connection) -> Option<String> {
    if let State::Ready(met) = connection.state() { Some(met.hello.machine.clone()) } else { None }
}

/// One machine may go by several names, this one too: a folder isn't copied into itself then either.
fn not_into_itself(
    from: Option<&String>,
    to: Option<&String>,
    paths: &[PathBuf],
    into: &Path,
) -> Result<(), Error> {
    let is_same = from.filter(|name| !name.is_empty()).is_some_and(|from| Some(from) == to);
    match paths.iter().find(|path| is_same && into.starts_with(path)) {
        None => Ok(()),
        Some(path) => {
            let text = format!("Can't put \"{}\" inside itself", path.display());
            Err(Error::new(Kind::InvalidArgument, text))
        }
    }
}

/// A folder of a job's own for a file that isn't ready yet. Deleted with it.
struct Stage(PathBuf);

impl Stage {
    fn new(cache: &Path) -> Result<Self, Error> {
        let base = cache.join("quoin/paste");
        let failed =
            |why: std::io::Error| system(&why).during(&format!("Can't make {}", base.display()));
        let mut private = std::fs::DirBuilder::new();
        private.mode(0o700);
        private.recursive(true).create(&base).map_err(failed)?;
        private.recursive(false);
        for number in 0..STAGES_MAX {
            let folder = base.join(format!("{}-{number}", std::process::id()));
            match private.create(&folder) {
                Ok(()) => return Ok(Self(folder)),
                Err(why) if why.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(why) => return Err(failed(why)),
            }
        }
        Err(failed(std::io::ErrorKind::AlreadyExists.into()))
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        // What can't be deleted is in the cache, where it does no harm.
        drop(std::fs::remove_dir_all(&self.0));
    }
}

/// A job on its own thread. However that ends, it is told, once.
struct Worker {
    tools: Tools,
    control: Arc<Control>,
    tell: Arc<dyn Fn(Report) + Send + Sync>,
    told: Option<Instant>,
    is_over: bool,
}

impl Drop for Worker {
    fn drop(&mut self) {
        if !self.is_over {
            let why = Error::new(Kind::Failed, "Quoin couldn't work on this");
            (self.tell)(Report::Finished(Done::default(), Err(why)));
        }
    }
}

impl Hooks for Worker {
    fn conflict(&mut self, from: &Path, to: &Path, to_is_folder: bool) -> (Choice, bool) {
        self.ask(Question::Conflict { from: from.to_owned(), to: to.to_owned(), to_is_folder })
    }

    fn error(&mut self, path: &Path, error: &Error) -> Answer {
        match self.ask(Question::Failed { path: path.to_owned(), error: error.clone() }).0 {
            Choice::Cancel => Answer::Cancel,
            Choice::Replace | Choice::Skip | Choice::KeepBoth => Answer::Skip,
        }
    }

    fn untrashable(&mut self, path: &Path) -> bool {
        self.ask(Question::Untrashable(path.to_owned())).0 == Choice::Replace
    }

    fn progress(&mut self, done: u64, total: u64, current: &Path) {
        let now = Instant::now();
        if self.told.is_some_and(|told| now.saturating_duration_since(told) < PROGRESS_EVERY) {
            return;
        }
        self.told = Some(now);
        let current = current.file_name().unwrap_or(current.as_os_str()).to_owned();
        (self.tell)(Report::Progress { done, total, current });
    }

    fn is_cancelled(&mut self) -> bool {
        self.control.is_cancelled()
    }

    fn upload_conflict(&mut self, target: &Path, linked: bool) -> Choice {
        self.ask(Question::Upload { path: target.to_owned(), is_linked: linked }).0
    }
}

impl Worker {
    fn run(mut self, task: Task) {
        let mut done = Done::default();
        let result = self.work(task, &mut done);
        self.is_over = true;
        (self.tell)(Report::Finished(done, result));
    }

    /// The user's answer; `Cancel` when the job was cancelled instead.
    fn ask(&self, question: Question) -> (Choice, bool) {
        let control = &self.control;
        *lock(&control.answer) = None;
        (self.tell)(Report::Question(question));
        let answer = lock(&control.answer);
        let waited = control
            .has_news
            .wait_while(answer, |answer| answer.is_none() && !control.is_cancelled());
        let answer = *waited.unwrap_or_else(PoisonError::into_inner);
        answer.filter(|_| !control.is_cancelled()).unwrap_or((Choice::Cancel, false))
    }

    /// The connection to a machine, once that has answered. Nothing is asked of it before: what waits
    /// to be sent would still be done there after the job was cancelled.
    fn reach(&self, host: &Host) -> Result<Arc<Connection>, Error> {
        let connection = self.tools.machines.connect(host)?;
        while connection.state() == State::Connecting {
            self.check()?;
            thread::sleep(LOOK_EVERY);
        }
        Ok(connection)
    }

    /// For what waits on another machine.
    fn cancelled(&self) -> impl Fn() -> bool + Send + Sync + 'static {
        let control = Arc::clone(&self.control);
        move || control.is_cancelled()
    }

    fn check(&self) -> Result<(), Error> {
        if self.control.is_cancelled() { Err(Error::cancelled()) } else { Ok(()) }
    }

    fn work(&mut self, task: Task, done: &mut Done) -> Result<(), Error> {
        match task {
            Task::Copy { what, into } => self.transfer(false, &what, &into, done),
            Task::Move { what, into } => self.transfer(true, &what, &into, done),
            Task::Trash(what) => self.on_one(&what, Work::Trash, done, |job, paths, done| {
                job.here(Operation::Trash, paths, done)
            }),
            Task::Delete(what) => self.on_one(&what, Work::Delete, done, |job, paths, done| {
                job.here(Operation::Delete, paths, done)
            }),
            Task::Rename { what, name } => {
                let there = Work::Rename { name: name.clone() };
                self.on_one(&[what], there, done, move |_, paths, done| {
                    let Some(path) = paths.first() else { return Ok(()) };
                    fs::rename(path, &name)?;
                    done.created.push(name);
                    Ok(())
                })
            }
            Task::Create { folder, name, item } => {
                let there = match item {
                    NewItem::File => {
                        Work::CreateFile { folder: path_there(&folder), name: name.clone() }
                    }
                    NewItem::Folder => {
                        Work::CreateFolder { folder: path_there(&folder), name: name.clone() }
                    }
                };
                self.on_one(&[folder], there, done, move |_, paths, done| {
                    let Some(path) = paths.first() else { return Ok(()) };
                    fs::create(path, &name, item)?;
                    done.created.push(name);
                    Ok(())
                })
            }
            Task::SetExecutable { what, executable } => {
                let there = if executable { Work::SetExecutable } else { Work::ClearExecutable };
                self.on_one(&what, there, done, |job, paths, _| {
                    fs::set_executable_each(paths, executable, job)
                })
            }
            Task::SetPermissions { what, rwx } => {
                self.on_one(&[what], Work::SetPermissions(rwx), done, |_, paths, _| {
                    let Some(path) = paths.first() else { return Ok(()) };
                    fs::set_permissions(path, rwx)
                })
            }
            Task::Fetch(files) => self.fetch(&files, done),
            Task::Upload { from, over, opened } => self.upload(from, &over, opened, done),
            Task::Run { folder, what, commands } => self.run_there(&folder, &what, commands),
            Task::Save { what, name, into } => self.save(&what, &name, &into, done),
        }
    }

    fn here(
        &mut self,
        operation: Operation<'_>,
        paths: &[PathBuf],
        done: &mut Done,
    ) -> Result<(), Error> {
        self.from(&mut Local, operation, paths, done)
    }

    fn from(
        &mut self,
        source: &mut dyn Source,
        operation: Operation<'_>,
        paths: &[PathBuf],
        done: &mut Done,
    ) -> Result<(), Error> {
        let settings = self.tools.settings.clone();
        let outcome = fs::run(source, operation, paths, self, &settings);
        done.created = outcome.created;
        outcome.result
    }

    fn there(
        &mut self,
        connection: &Connection,
        work: Work,
        paths: &[PathBuf],
        done: &mut Done,
    ) -> Result<(), Error> {
        let (made, result) = connection.run(work, paths, self);
        done.created = made.names;
        done.uploaded = made.uploaded;
        result
    }

    /// What only concerns files of one machine: `there` is done by the other one, or `here`.
    fn on_one(
        &mut self,
        what: &[Place],
        there: Work,
        done: &mut Done,
        here: impl FnOnce(&mut Self, &[PathBuf], &mut Done) -> Result<(), Error>,
    ) -> Result<(), Error> {
        match Side::of(what).ok_or_else(one_at_a_time)? {
            Side::Here(paths) => here(self, &paths, done),
            Side::There(host, paths) => {
                let connection = self.reach(&host)?;
                self.there(&connection, there, &paths, done)
            }
        }
    }

    fn transfer(
        &mut self,
        is_move: bool,
        what: &[Place],
        into: &Place,
        done: &mut Done,
    ) -> Result<(), Error> {
        let from =
            Side::of(what).ok_or_else(|| unsupported("Copy or move from one machine at a time"))?;
        let Some(to) = into.host() else {
            let into = &path_there(into);
            let operation =
                if is_move { Operation::Move { into } } else { Operation::Copy { into } };
            return match from {
                Side::Here(paths) => self.here(operation, &paths, done),
                Side::There(host, paths) => {
                    let connection = self.reach(&host)?;
                    let there = machine_of(&connection);
                    not_into_itself(there.as_ref(), Some(&peer::machine_id()), &paths, into)?;
                    let mut source = connection.open_session(is_move).source(self.cancelled());
                    self.from(&mut source, operation, &paths, done)
                }
            };
        };
        let taker = self.reach(to)?;
        let into = &path_there(into);
        // The other machine may read these, and delete them after a move, while this lasts.
        let (paths, giver, shared) = match from {
            Side::There(host, paths) if host == *to => (paths, None, None),
            Side::There(host, paths) => {
                let giver = self.reach(&host)?;
                not_into_itself(
                    machine_of(&giver).as_ref(),
                    machine_of(&taker).as_ref(),
                    &paths,
                    into,
                )?;
                let session = giver.open_session_for(is_move, &paths)?;
                let shared = taker.share(&paths, is_move, Some(session))?;
                (paths, Some(giver), Some(shared))
            }
            Side::Here(paths) => {
                not_into_itself(
                    Some(&peer::machine_id()),
                    machine_of(&taker).as_ref(),
                    &paths,
                    into,
                )?;
                let shared = taker.share(&paths, is_move, None)?;
                (paths, None, Some(shared))
            }
        };
        let from_asker = shared.as_ref().map(peer::Shared::session);
        let into = into.clone();
        let work =
            if is_move { Work::Move { into, from_asker } } else { Work::Copy { into, from_asker } };
        let result = self.there(&taker, work, &paths, done);
        drop((shared, giver));
        result
    }

    fn upload(
        &mut self,
        from: PathBuf,
        over: &Place,
        opened: Token,
        done: &mut Done,
    ) -> Result<(), Error> {
        let host = over.host().ok_or_else(|| unsupported("That is on this machine"))?;
        let connection = self.reach(host)?;
        let paths = [from];
        let shared = connection.share(&paths, false, None)?;
        let from_asker = Some(shared.session());
        let work = Work::Upload { over: path_there(over), opened, from_asker };
        self.there(&connection, work, &paths, done)
    }

    fn run_there(
        &mut self,
        folder: &Place,
        what: &[Place],
        commands: Vec<Vec<OsString>>,
    ) -> Result<(), Error> {
        if commands.is_empty() || !commands.iter().all(|command| fits_in_a_job(command)) {
            let text = "That command is too long to run there";
            return Err(Error::new(Kind::InvalidArgument, text));
        }
        let host = folder.host().ok_or_else(|| unsupported("That is on this machine"))?;
        // What it is about: the folder, if nothing else.
        let what = if what.is_empty() { std::slice::from_ref(folder) } else { what };
        let paths = match Side::of(what) {
            Some(Side::There(there, paths)) if there == *host => paths,
            Some(_) | None => return Err(one_at_a_time()),
        };
        let connection = self.reach(host)?;
        for command in commands {
            let work = Work::Run { folder: path_there(folder), command };
            self.there(&connection, work, &paths, &mut Done::default())?;
            self.check()?;
        }
        Ok(())
    }

    /// Brings each file, or asks what to do without it. None is left if it is cancelled, as they
    /// aren't opened then.
    fn fetch(&mut self, files: &[(Place, PathBuf)], done: &mut Done) -> Result<(), Error> {
        let result = self.fetch_all(files, done);
        if result.is_err() {
            for fetched in std::mem::take(&mut done.fetched) {
                drop(std::fs::remove_file(fetched.here)); // else it is cleaned up some day
            }
        }
        result
    }

    fn fetch_all(&mut self, files: &[(Place, PathBuf)], done: &mut Done) -> Result<(), Error> {
        let Some(Side::There(host, paths)) = Side::of(files.iter().map(|(place, _)| place)) else {
            return Err(unsupported("Open files from one other machine at a time"));
        };
        let connection = self.reach(&host)?;
        let mut source = connection.open_session(false).source(self.cancelled());
        // First all of their sizes, for the progress.
        let mut total = 0_u64;
        let mut real = Vec::new();
        for path in &paths {
            let found = source.resolve(path).and_then(|path| {
                let details = source.details(&path)?;
                if details.kind() != Type::File {
                    return Err(Error::new(Kind::NotRegularFile, "Not a file"));
                }
                total = total.saturating_add(details.size);
                Ok((path, details.size))
            });
            real.push(found);
        }
        let met = match connection.state() {
            State::Ready(met) => Some(met),
            State::Connecting | State::Ended(_) => None,
        };
        let mut so_far = 0;
        for (index, ((path, (_, folder)), real)) in paths.iter().zip(files).zip(real).enumerate() {
            self.check()?;
            let name = path.file_name().unwrap_or_default();
            let here = folder.join(name);
            let fetched = real.and_then(|(real, size)| {
                let far = (&mut so_far, total);
                let was_read = self.fetch_one(&mut source, (&real, size), &here, far)?;
                Ok((real, was_read))
            });
            match fetched {
                Ok((real, was_read)) => {
                    let there = Place::there(&host, &real).ok_or_else(one_at_a_time)?;
                    let met = met.clone();
                    done.fetched.push(Fetched { index, here, there, was_read, met });
                }
                Err(why) => {
                    self.check()?;
                    let why = why.during(&format!("Can't open {}", name.display()));
                    if self.error(path, &why) == Answer::Cancel {
                        return Err(Error::cancelled());
                    }
                }
            }
        }
        self.check()
    }

    fn fetch_one(
        &mut self,
        source: &mut dyn Source,
        (there, size): (&Path, u64),
        here: &Path,
        (so_far, total): (&mut u64, u64),
    ) -> Result<Token, Error> {
        let changed = || Error::new(Kind::Failed, "It changed while it was copied");
        let mut left = size;
        let mut from = source.open(there)?;
        let mut to = NewFile::create(here, 0o600)?;
        let mut buffer = vec![0; DATA_MAX];
        loop {
            self.check()?;
            let size = from.read(&mut buffer)?;
            let Some(piece) = buffer.get(..size).filter(|piece| !piece.is_empty()) else { break };
            to.file.write_all(piece).map_err(|why| system(&why))?;
            let size = u64::try_from(size).unwrap_or_default();
            // Whoever sends more than it said may never stop.
            left = left.checked_sub(size).ok_or_else(changed)?;
            *so_far = so_far.saturating_add(size);
            self.progress(*so_far, total, there);
        }
        let was_read = from.state().ok_or_else(changed)?;
        to.finish()?;
        Ok(was_read)
    }

    /// Makes the file in a folder of its own first, and then puts it in place as a copy is, so that
    /// what is there already is asked about.
    fn save(
        &mut self,
        what: &Pasted,
        name: &OsString,
        into: &Place,
        done: &mut Done,
    ) -> Result<(), Error> {
        check_name(name)?;
        let stage = Stage::new(&self.tools.cache)?;
        let file = stage.0.join(name);
        match what {
            Pasted::Bytes(bytes) => {
                let mut new = NewFile::create(&file, 0o666)?;
                new.file.write_all(bytes).map_err(|why| system(&why))?;
                new.is_whole = true;
            }
            Pasted::Url(url) => download(url, &file, &mut |bytes| {
                self.progress(bytes, 0, &file);
                !self.control.is_cancelled()
            })?,
        }
        self.check()?;
        let what = Place::here(&file)
            .ok_or_else(|| Error::new(Kind::InvalidFilename, "The cache has no usable path"))?;
        // Moved, where that saves writing it twice.
        self.transfer(into.host().is_none(), &[what], into, done)
    }
}

/// A file that is deleted again unless all of it came.
struct NewFile<'a> {
    path: &'a Path,
    file: File,
    is_whole: bool,
}

impl<'a> NewFile<'a> {
    fn create(path: &'a Path, mode: u32) -> Result<Self, Error> {
        let file = File::options().write(true).create_new(true).mode(mode).open(path);
        let file =
            file.map_err(|why| system(&why).during(&format!("Can't write {}", path.display())))?;
        Ok(Self { path, file, is_whole: false })
    }

    /// It is there, and stays there.
    fn finish(mut self) -> Result<(), Error> {
        self.file.sync_all().map_err(|why| system(&why))?;
        self.is_whole = true;
        Ok(())
    }
}

impl Drop for NewFile<'_> {
    fn drop(&mut self) {
        if !self.is_whole {
            drop(std::fs::remove_file(self.path));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_does_not_go_into_itself_by_another_name_of_its_machine() {
        let check = |from: Option<&str>, to: Option<&str>, into: &str| {
            let [from, to] = [from, to].map(|name| name.map(str::to_owned));
            not_into_itself(
                from.as_ref(),
                to.as_ref(),
                &["/h/a".into(), "/h/d".into()],
                Path::new(into),
            )
            .is_ok()
        };
        for into in ["/h/d", "/h/d/sub"] {
            assert!(!check(Some("m1"), Some("m1"), into), "{into}");
            assert!(check(Some("m1"), Some("m2"), into), "{into}");
            assert!(check(Some(""), Some(""), into), "unknown ones may differ");
            assert!(check(None, None, into), "{into}");
        }
        assert!(check(Some("m1"), Some("m1"), "/h/dd") && check(Some("m1"), Some("m1"), "/h"));
    }

    /// A worker, and what it says.
    fn worker() -> (Worker, std::sync::mpsc::Receiver<Report>) {
        let ssh = crate::Ssh { command: Vec::new(), serve: None, build: String::new() };
        let machines = Arc::new(Machines::new(ssh, crate::Times::default(), |_, _| ()));
        let tools = Tools { machines, settings: Settings::default(), cache: PathBuf::new() };
        let (tell, reports) = std::sync::mpsc::channel();
        let worker = Worker {
            tools,
            control: Arc::default(),
            tell: Arc::new(move |report| drop(tell.send(report))),
            told: None,
            is_over: false,
        };
        (worker, reports)
    }

    #[test]
    fn a_job_that_breaks_off_says_so() {
        let (worker, reports) = worker();
        drop(worker);
        assert!(matches!(reports.try_recv(), Ok(Report::Finished(_, Err(_)))));
        assert!(reports.try_recv().is_err(), "once");
    }

    #[test]
    fn a_cancelled_job_knows_it() {
        let (mut worker, _reports) = worker();
        assert!(!worker.is_cancelled() && worker.check().is_ok() && !worker.cancelled()());
        Job(Arc::clone(&worker.control)).cancel();
        assert!(worker.is_cancelled() && worker.check().is_err() && worker.cancelled()());
    }

    #[test]
    fn progress_is_told_now_and_then() {
        let (mut worker, reports) = worker();
        for done in 0..100 {
            worker.progress(done, 100, Path::new("/a/file"));
        }
        let first = Report::Progress { done: 0, total: 100, current: "file".into() };
        assert_eq!(reports.try_recv(), Ok(first));
        assert!(reports.try_iter().count() < 10, "a hundred take no time");
        thread::sleep(PROGRESS_EVERY);
        worker.progress(100, 100, Path::new("/a/file"));
        assert!(
            reports.try_iter().any(|report| matches!(report, Report::Progress { done: 100, .. }))
        );
    }
}
