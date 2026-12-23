//! Running the other side's jobs here: its questions and progress go back to where the user is.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use base::{Choice, Error, Kind, lock};
use fs::{Answer, Hooks, Job as Operation, Local, NewItem, Settings, Source, Upload};
use proto::{Malformed, Message, PATH_MAX, Question, Work};

use crate::asker::{Asked, Made};
use crate::{Asker, Outbox};

/// Jobs at once.
const JOBS_MAX: usize = 8;
/// Sources of jobs that haven't started yet, all together.
const SOURCES_MAX: usize = 1_000_000;
/// The least time between two reports of progress.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);
/// A job goes as deep into folders as [`fs::DEPTH_MAX`] allows, and the usual 2 MiB are little for it.
const STACK: usize = 16 << 20;

/// A running job, as the other threads see it.
#[derive(Debug, Default)]
struct Running {
    is_cancelled: AtomicBool,
    /// What the user chose, and whether that is for all.
    answer: Mutex<Option<(Choice, bool)>>,
    has_news: Condvar,
}

impl Running {
    fn is_cancelled(&self) -> bool {
        self.is_cancelled.load(Ordering::Acquire)
    }

    fn cancel(&self) {
        let answer = lock(&self.answer); // so that nobody is just about to wait
        self.is_cancelled.store(true, Ordering::Release);
        drop(answer);
        self.has_news.notify_all();
    }
}

#[derive(Debug, Default)]
struct State {
    /// Sources that have come, for the job that will come on the same channel.
    sources: HashMap<u64, Vec<PathBuf>>,
    running: HashMap<u64, Arc<Running>>,
    is_ended: bool,
}

/// Runs jobs, each on a thread of its own.
#[derive(Debug)]
pub struct Jobs {
    asker: Arc<Asker>,
    out: Arc<Outbox>,
    settings: Settings,
    state: Mutex<State>,
    /// One has ended.
    has_ended: Condvar,
}

/// A job on its own thread. However that ends, the other side hears of it, once.
struct Job {
    jobs: Arc<Jobs>,
    channel: u64,
    running: Arc<Running>,
    told: Option<Instant>,
    is_over: bool,
}

impl Job {
    fn say(&self, message: &Message) {
        self.jobs.out.answer(self.channel, message);
    }

    /// Makes its place free. Before the last word, which may bring the next job at once.
    fn end(&mut self) {
        self.is_over = true;
        lock(&self.jobs.state).running.remove(&self.channel);
        self.jobs.has_ended.notify_all();
    }

    fn finish(&mut self, made: Made, result: Result<(), Error>) {
        self.end();
        if let Some(token) = made.uploaded {
            self.say(&Message::Uploaded(token));
        }
        self.say(&Message::Created(made.names));
        self.say(&result.map_or_else(Message::Failed, |()| Message::Done));
    }

    /// The user's answer; `None` when the job was cancelled instead, or it can't be asked.
    fn ask(&self, mut question: Question) -> Option<(Choice, bool)> {
        shorten(&mut question);
        *lock(&self.running.answer) = None;
        self.jobs.out.put(self.channel, &Message::Question(question)).ok()?;
        let answer = lock(&self.running.answer);
        let waited = self
            .running
            .has_news
            .wait_while(answer, |answer| answer.is_none() && !self.running.is_cancelled());
        let answer = *waited.unwrap_or_else(PoisonError::into_inner);
        answer.filter(|_| !self.running.is_cancelled())
    }
}

/// What fails because its path is too long is asked about, too: with the end of it.
fn shorten(question: &mut Question) {
    let cut = |path: &mut PathBuf| {
        if path.as_os_str().len() > PATH_MAX {
            *path = Path::new("/…").join(path.file_name().unwrap_or_default());
        }
    };
    match question {
        Question::Conflict { from, to, .. } => {
            cut(from);
            cut(to);
        }
        Question::Failed { path, .. }
        | Question::Untrashable(path)
        | Question::Upload { path, .. } => cut(path),
    }
}

impl Hooks for Job {
    fn conflict(&mut self, from: &Path, to: &Path, to_is_folder: bool) -> (Choice, bool) {
        let (from, to) = (from.to_owned(), to.to_owned());
        self.ask(Question::Conflict { from, to, to_is_folder }).unwrap_or((Choice::Cancel, false))
    }

    fn error(&mut self, path: &Path, error: &Error) -> Answer {
        match self.ask(Question::Failed { path: path.to_owned(), error: error.clone() }) {
            Some((Choice::Replace | Choice::Skip | Choice::KeepBoth, _)) => Answer::Skip,
            Some((Choice::Cancel, _)) | None => Answer::Cancel,
        }
    }

    fn untrashable(&mut self, path: &Path) -> bool {
        matches!(self.ask(Question::Untrashable(path.to_owned())), Some((Choice::Replace, _)))
    }

    fn progress(&mut self, done: u64, total: u64, current: &Path) {
        let now = Instant::now();
        if self.told.is_some_and(|told| now.saturating_duration_since(told) < PROGRESS_EVERY) {
            return;
        }
        self.told = Some(now);
        let current = current.as_os_str().to_owned();
        // What is too long to be said isn't worth stopping for.
        let progress = Message::Progress { done, total, current };
        self.jobs.out.put(self.channel, &progress).unwrap_or_default();
    }

    fn is_cancelled(&mut self) -> bool {
        self.running.is_cancelled()
    }

    fn upload_conflict(&mut self, target: &Path, linked: bool) -> Choice {
        let question = Question::Upload { path: target.to_owned(), is_linked: linked };
        self.ask(question).map_or(Choice::Cancel, |(choice, _)| choice)
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if !self.is_over {
            self.end();
            let why = Error::new(Kind::Failed, "The other machine couldn't do this");
            self.say(&Message::Failed(why));
        }
    }
}

impl Job {
    /// Where a copy reads from: the asking side, if `session` is one of its own.
    fn source(&self, session: Option<u64>) -> Box<dyn Source> {
        let Some(session) = session else { return Box::new(Local) };
        let running = Arc::clone(&self.running);
        Box::new(Asked::new(&self.jobs.asker, session, move || running.is_cancelled()))
    }

    fn operate(
        &mut self,
        session: Option<u64>,
        operation: Operation<'_>,
        sources: &[PathBuf],
        made: &mut Made,
    ) -> Result<(), Error> {
        let jobs = Arc::clone(&self.jobs);
        let mut source = self.source(session);
        let outcome = fs::run(&mut *source, operation, sources, self, &jobs.settings);
        made.names = outcome.created;
        outcome.result
    }

    fn upload(
        &mut self,
        session: Option<u64>,
        upload: &Upload<'_>,
        made: &mut Made,
    ) -> Result<(), Error> {
        let jobs = Arc::clone(&self.jobs);
        let mut source = self.source(session);
        if let Some(written) = fs::upload(&mut *source, upload, self, &jobs.settings)? {
            made.names.push(written.name);
            made.uploaded = Some(written.token);
        }
        Ok(())
    }

    fn work(&mut self, work: Work, sources: &[PathBuf], made: &mut Made) -> Result<(), Error> {
        let one = || match sources {
            [one] => Ok(one.as_path()),
            _ => Err(Error::new(Kind::InvalidArgument, "One item at a time")),
        };
        match work {
            Work::Copy { into, from_asker } => {
                self.operate(from_asker, Operation::Copy { into: &into }, sources, made)
            }
            Work::Move { into, from_asker } => {
                self.operate(from_asker, Operation::Move { into: &into }, sources, made)
            }
            Work::Trash => self.operate(None, Operation::Trash, sources, made),
            Work::Delete => self.operate(None, Operation::Delete, sources, made),
            Work::Upload { over, opened, from_asker } => {
                let upload = Upload { from: one()?, target: &over, base: opened };
                self.upload(from_asker, &upload, made)
            }
            Work::Rename { name } => {
                fs::rename(one()?, &name)?;
                made.names.push(name);
                Ok(())
            }
            Work::CreateFile { folder, name } => {
                one()?;
                fs::create(&folder, &name, NewItem::File)?;
                made.names.push(name);
                Ok(())
            }
            Work::CreateFolder { folder, name } => {
                one()?;
                fs::create(&folder, &name, NewItem::Folder)?;
                made.names.push(name);
                Ok(())
            }
            Work::SetExecutable => fs::set_executable_each(sources, true, self),
            Work::ClearExecutable => fs::set_executable_each(sources, false, self),
            Work::SetPermissions(rwx) => fs::set_permissions(one()?, rwx),
            Work::Run { folder, command } => {
                self.progress(0, 0, Path::new(command.first().map_or("".as_ref(), |name| &**name)));
                programs::run(&command, &folder, &mut || self.running.is_cancelled())
            }
        }
    }
}

impl Jobs {
    #[must_use]
    pub fn new(asker: Arc<Asker>, out: Arc<Outbox>, settings: Settings) -> Self {
        let (state, has_ended) = (Mutex::default(), Condvar::new());
        Self { asker, out, settings, state, has_ended }
    }

    /// Some of the sources for the job that will come on this channel.
    ///
    /// # Errors
    /// `Malformed` when there are too many.
    pub fn add_sources(&self, channel: u64, more: Vec<PathBuf>) -> Result<(), Malformed> {
        let mut state = lock(&self.state);
        let waiting = state.sources.values().map(Vec::len).fold(more.len(), usize::saturating_add);
        if channel == 0 || waiting > SOURCES_MAX {
            return Err(Malformed);
        }
        state.sources.entry(channel).or_default().extend(more);
        Ok(())
    }

    /// Starts a job with the sources that came before it.
    ///
    /// # Errors
    /// `Malformed` when none came, or one is running on this channel.
    pub fn start(self: &Arc<Self>, channel: u64, work: Work) -> Result<(), Malformed> {
        let mut state = lock(&self.state);
        let sources = state.sources.remove(&channel).ok_or(Malformed)?;
        if state.running.contains_key(&channel) {
            return Err(Malformed);
        }
        if state.is_ended || state.running.len() >= JOBS_MAX {
            drop(state);
            let why = Error::new(Kind::Busy, "Too many jobs at once");
            self.out.answer(channel, &Message::Failed(why));
            return Ok(());
        }
        let running = Arc::new(Running::default());
        state.running.insert(channel, Arc::clone(&running));
        drop(state);
        let mut job = Job { jobs: Arc::clone(self), channel, running, told: None, is_over: false };
        let thread = thread::Builder::new().name("job".to_owned()).stack_size(STACK);
        let started = thread.spawn(move || {
            let mut made = Made::default();
            let result = job.work(work, &sources, &mut made);
            job.finish(made, result);
        });
        // Without a thread, the job has been dropped, and so answered.
        drop(started);
        Ok(())
    }

    /// The user's answer to a job's question. One that has ended needs none.
    pub fn answer(&self, channel: u64, choice: Choice, for_all: bool) {
        if let Some(running) = lock(&self.state).running.get(&channel) {
            *lock(&running.answer) = Some((choice, for_all));
            running.has_news.notify_all();
        }
    }

    pub fn cancel(&self, channel: u64) {
        if let Some(running) = lock(&self.state).running.get(&channel) {
            running.cancel();
        }
    }

    /// Cancels all of them, and waits for them to clean up; for `patience` at most.
    pub fn end(&self, patience: Duration) {
        let mut state = lock(&self.state);
        state.is_ended = true;
        state.running.values().for_each(|running| running.cancel());
        let waited =
            self.has_ended.wait_timeout_while(state, patience, |state| !state.running.is_empty());
        drop(waited);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_has_too_long_a_path_is_asked_about_all_the_same() {
        let long = Path::new("/").join("folder/".repeat(PATH_MAX / 7)).join("file.txt");
        let error = Error::new(Kind::FilenameTooLong, "too long");
        let mut question = Question::Failed { path: long, error: error.clone() };
        shorten(&mut question);
        assert_eq!(question, Question::Failed { path: "/…/file.txt".into(), error });
        let short = Question::Untrashable("/a/b".into());
        let mut question = short.clone();
        shorten(&mut question);
        assert_eq!(question, short);
    }
}
