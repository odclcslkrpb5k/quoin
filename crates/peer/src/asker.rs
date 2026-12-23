//! Asking the other side: for its files, as the source of a copy, and to do a job.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fmt;
use std::os::fd::BorrowedFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base::{Choice, Details, Error, Info, Kind, Token, lock};
use fs::{Answer, Hooks, Item, Source, SourceFile};
use proto::{Malformed, Message, Question, SERVER_CHANNEL, Work};

use crate::Outbox;

/// Bytes of a file that may be on the way at once.
const WINDOW: u32 = 1 << 20;
const WINDOW_SIZE: usize = 1 << 20;
/// The most entries of a folder that are taken from the other side, and names of what a job made.
const NAMES_MAX: usize = 4_000_000;
/// How often a waiting thread looks whether it was cancelled.
const LOOK_EVERY: Duration = Duration::from_millis(100);

#[derive(Debug)]
struct Calls {
    /// Where the answers on each channel go.
    open: HashMap<u64, Asking>,
    /// How many are using the other side: calls, sessions, and whoever has a [`Use`].
    uses: usize,
    /// When the last of them ended, or it was last taken out to be used.
    unused_since: Instant,
    /// Why there will be no more of them.
    ended: Option<Error>,
}

/// Who waits on a channel.
#[derive(Debug)]
struct Asking {
    answers: Sender<Message>,
    /// Bytes of a file that have come, and weren't looked at yet.
    waiting: Arc<AtomicUsize>,
}

fn size_of_data(message: &Message) -> usize {
    if let Message::Data(data) = message { data.len() } else { 0 }
}

/// One side's questions, and who waits for which answer.
#[derive(Debug)]
pub struct Asker {
    out: Arc<Outbox>,
    /// In the number of each channel that is opened here, so that the two sides never open the same.
    side: u64,
    next: AtomicU64,
    calls: Mutex<Calls>,
}

/// While there is one, the other side is in use.
#[derive(Debug)]
pub struct Use(Arc<Asker>);

impl Drop for Use {
    fn drop(&mut self) {
        let mut calls = lock(&self.0.calls);
        calls.uses = calls.uses.saturating_sub(1);
        calls.unused_since = Instant::now();
    }
}

/// Is it something that answers a question?
const fn is_answer(message: &Message) -> bool {
    matches!(
        message,
        Message::Failed(_)
            | Message::Listing { .. }
            | Message::Stated(_)
            | Message::Data(_)
            | Message::End { .. }
            | Message::Removed
            | Message::Question(_)
            | Message::Progress { .. }
            | Message::Created(_)
            | Message::Done
            | Message::Resolved(_)
            | Message::Uploaded(_)
            | Message::Info(_)
    )
}

impl Asker {
    /// The server's.
    #[must_use]
    pub fn of_server(out: Arc<Outbox>) -> Self {
        Self::new(out, SERVER_CHANNEL)
    }

    /// The window's.
    #[must_use]
    pub fn of_window(out: Arc<Outbox>) -> Self {
        Self::new(out, 0)
    }

    fn new(out: Arc<Outbox>, side: u64) -> Self {
        let calls =
            Calls { open: HashMap::new(), uses: 0, unused_since: Instant::now(), ended: None };
        Self { out, side, next: AtomicU64::new(1), calls: Mutex::new(calls) }
    }

    /// A channel that nothing was said on yet.
    pub fn new_channel(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed) | self.side
    }

    /// Keeps [`Self::end_if_unused`] from ending it.
    #[must_use]
    pub fn begin_use(self: &Arc<Self>) -> Use {
        let mut calls = lock(&self.calls);
        calls.uses = calls.uses.saturating_add(1);
        Use(Arc::clone(self))
    }

    /// Somebody is about to use it. `false`: it has ended, and they need another.
    #[must_use]
    pub fn is_ready_to_use(&self) -> bool {
        let mut calls = lock(&self.calls);
        calls.unused_since = Instant::now();
        calls.ended.is_none()
    }

    /// Ends it like [`Self::end`] if nobody has used it for `time`, and says whether it did.
    #[must_use]
    pub fn end_if_unused(&self, time: Duration, why: impl FnOnce() -> Error) -> bool {
        let mut calls = lock(&self.calls);
        let is_unused = calls.uses == 0 && calls.unused_since.elapsed() >= time;
        if is_unused {
            calls.ended.get_or_insert_with(why);
        }
        is_unused
    }

    /// Opens a session, in which the other side's files can be read. `keeps_record`: for a move, so
    /// that it can delete what was moved, where it is still as it was.
    #[must_use]
    pub fn open_session(self: &Arc<Self>, keeps_record: bool) -> Arc<Session> {
        let session = Session { id: self.new_channel(), used: self.begin_use() };
        self.tell(session.id, &Message::Session { keeps_record });
        Arc::new(session)
    }

    /// The same, for `paths` and what is in them alone, whatever is asked for in it: for passing it on
    /// to a third machine.
    ///
    /// # Errors
    /// When one of them is too long to be said.
    pub fn open_session_for(
        self: &Arc<Self>,
        keeps_record: bool,
        paths: &[PathBuf],
    ) -> Result<Arc<Session>, Error> {
        let session = self.open_session(keeps_record);
        self.out.put(session.id, &Message::Sources(paths.to_vec()))?;
        Ok(session)
    }

    /// Says something that has neither name nor path, so it can be said.
    fn tell(&self, channel: u64, message: &Message) {
        self.out.put(channel, message).unwrap_or_default();
    }

    /// What Properties shows of a file there. Blocks until it is known.
    ///
    /// # Errors
    /// What the other side says, or that it is gone.
    pub fn info(
        self: &Arc<Self>,
        path: &Path,
        is_cancelled: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Result<Info, Error> {
        let is_cancelled: IsCancelled = Arc::new(is_cancelled);
        let call = self.call(&Message::GetInfo(path.to_owned()), &is_cancelled)?;
        let Message::Info(info) = call.next()? else { return Err(not_understood()) };
        Ok(info)
    }

    /// Has the other side do `work` with `sources`. Blocks until it is done. Its questions go to
    /// `hooks`; if they say it is cancelled, the other side is told, and has the last word.
    ///
    /// # Errors
    /// Those of the job, in what it made until then, too.
    pub fn run(
        self: &Arc<Self>,
        work: Work,
        sources: &[PathBuf],
        hooks: &mut dyn Hooks,
    ) -> (Made, Result<(), Error>) {
        let mut made = Made::default();
        let result = self.run_job(work, sources, hooks, &mut made);
        (made, result)
    }

    fn run_job(
        self: &Arc<Self>,
        work: Work,
        sources: &[PathBuf],
        hooks: &mut dyn Hooks,
        made: &mut Made,
    ) -> Result<(), Error> {
        let never: IsCancelled = Arc::new(|| false);
        let call = self.call(&Message::Sources(sources.to_vec()), &never)?;
        call.say(&Message::Job(work))?;
        let mut is_told = false;
        let mut stop = |call: &Call| {
            if !std::mem::replace(&mut is_told, true) {
                self.tell(call.channel, &Message::Cancel);
            }
        };
        loop {
            // Looked at before each answer, too: progress may come faster than one waits for it.
            if hooks.is_cancelled() {
                stop(&call);
            }
            let Some(answer) = call.poll()? else { continue };
            match answer {
                Message::Question(question) => {
                    let (choice, for_all) = ask(hooks, question);
                    call.say(&Message::Answer { choice, for_all })?;
                }
                Message::Progress { done, total, current } => {
                    hooks.progress(done, total, Path::new(&current));
                }
                Message::Created(names) => {
                    made.names.extend(names);
                    if made.names.len() > NAMES_MAX {
                        stop(&call);
                        return Err(not_understood());
                    }
                }
                Message::Uploaded(token) => made.uploaded = Some(token),
                Message::Done => return Ok(()),
                Message::Failed(why) => return Err(why),
                Message::Listing { .. }
                | Message::Stated(_)
                | Message::Data(_)
                | Message::End { .. }
                | Message::Removed
                | Message::Info(_)
                | Message::Resolved(_)
                | Message::Hello(_)
                | Message::Scan(_)
                | Message::Git { .. }
                | Message::Pong
                | Message::Watch(_)
                | Message::Unwatch
                | Message::GetInfo(_)
                | Message::Resolve(_)
                | Message::Ping
                | Message::Session { .. }
                | Message::Forget
                | Message::Sources(_)
                | Message::Job(_)
                | Message::Answer { .. }
                | Message::List { .. }
                | Message::Lstat { .. }
                | Message::Read { .. }
                | Message::Credit(_)
                | Message::Remove { .. }
                | Message::Cancel => {
                    stop(&call);
                    return Err(not_understood());
                }
            }
        }
    }

    /// Hands an answer to whoever waits for it. Gives back what nobody here does.
    ///
    /// # Errors
    /// `Malformed` when something else comes on the channel of a question, or more of a file than was
    /// allowed.
    pub fn take(&self, channel: u64, message: Message) -> Result<Option<Message>, Malformed> {
        let calls = lock(&self.calls);
        let Some(call) = calls.open.get(&channel) else { return Ok(Some(message)) };
        if !is_answer(&message) {
            return Err(Malformed);
        }
        let size = size_of_data(&message);
        let before = call.waiting.fetch_add(size, Ordering::AcqRel);
        if before.saturating_add(size) > WINDOW_SIZE {
            return Err(Malformed);
        }
        // Whoever asked may just be leaving.
        drop(call.answers.send(message));
        Ok(None)
    }

    /// Everything that is asked, now or later, fails with this.
    pub fn end(&self, why: Error) {
        let mut calls = lock(&self.calls);
        calls.ended.get_or_insert(why);
        calls.open.clear();
    }

    /// Asks `question`, on a channel of its own.
    fn call(
        self: &Arc<Self>,
        question: &Message,
        is_cancelled: &IsCancelled,
    ) -> Result<Call, Error> {
        let (sender, answers) = channel();
        let waiting = Arc::new(AtomicUsize::new(0));
        let channel = self.new_channel();
        // Before the lock, which it takes when it goes.
        let used = self.begin_use();
        let mut calls = lock(&self.calls);
        if let Some(why) = &calls.ended {
            return Err(why.clone());
        }
        let asking = Asking { answers: sender, waiting: Arc::clone(&waiting) };
        calls.open.insert(channel, asking);
        drop(calls);
        let is_cancelled = Arc::clone(is_cancelled);
        let call = Call { used, channel, answers, waiting, is_cancelled };
        call.say(question)?;
        Ok(call)
    }
}

/// Asked while waiting for the other side.
type IsCancelled = Arc<dyn Fn() -> bool + Send + Sync>;

/// A question that has been asked.
struct Call {
    used: Use,
    channel: u64,
    answers: Receiver<Message>,
    waiting: Arc<AtomicUsize>,
    is_cancelled: IsCancelled,
}

impl Call {
    const fn asker(&self) -> &Arc<Asker> {
        &self.used.0
    }

    fn say(&self, message: &Message) -> Result<(), Error> {
        Ok(self.asker().out.put(self.channel, message)?)
    }

    /// The next answer, if it comes within a moment.
    fn poll(&self) -> Result<Option<Message>, Error> {
        match self.answers.recv_timeout(LOOK_EVERY) {
            Ok(Message::Failed(why)) => Err(why),
            Ok(answer) => {
                self.waiting.fetch_sub(size_of_data(&answer), Ordering::AcqRel);
                Ok(Some(answer))
            }
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => {
                let ended = lock(&self.asker().calls).ended.clone();
                Err(ended.unwrap_or_else(not_understood))
            }
        }
    }

    /// The next answer.
    fn next(&self) -> Result<Message, Error> {
        loop {
            // First: answers may come faster than one waits for them.
            if (self.is_cancelled)() {
                return Err(Error::cancelled());
            }
            if let Some(answer) = self.poll()? {
                return Ok(answer);
            }
        }
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        lock(&self.asker().calls).open.remove(&self.channel);
    }
}

fn not_understood() -> Error {
    let text = "The other machine answered with something Quoin doesn't understand";
    Error::new(Kind::InvalidData, text)
}

/// What a job there made.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Made {
    pub names: Vec<OsString>,
    /// The new file of an upload.
    pub uploaded: Option<Token>,
}

/// Has the user answer a question of the other side's.
fn ask(hooks: &mut dyn Hooks, question: Question) -> (Choice, bool) {
    match question {
        Question::Conflict { from, to, to_is_folder } => hooks.conflict(&from, &to, to_is_folder),
        Question::Failed { path, error } => match hooks.error(&path, &error) {
            Answer::Skip => (Choice::Skip, false),
            Answer::Cancel => (Choice::Cancel, false),
        },
        Question::Untrashable(path) if hooks.untrashable(&path) => (Choice::Replace, false),
        Question::Untrashable(_) => (Choice::Skip, false),
        Question::Upload { path, is_linked } => (hooks.upload_conflict(&path, is_linked), false),
    }
}

/// A session that this side opened. The other one forgets it when this is dropped.
#[derive(Debug)]
pub struct Session {
    id: u64,
    used: Use,
}

impl Session {
    /// The files there, as the source of a copy. Waiting for them ends when `is_cancelled`.
    #[must_use]
    pub fn source(
        self: &Arc<Self>,
        is_cancelled: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Asked {
        let session = Some(Arc::clone(self));
        Asked { _opened: session, ..Asked::new(&self.used.0, self.id, is_cancelled) }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.used.0.tell(self.id, &Message::Forget);
    }
}

/// The other side's files, as one of its sessions lets them be seen.
pub struct Asked {
    asker: Arc<Asker>,
    id: u64,
    /// Kept open, if it was opened here.
    _opened: Option<Arc<Session>>,
    is_cancelled: IsCancelled,
}

impl fmt::Debug for Asked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Asked").field("id", &self.id).finish_non_exhaustive()
    }
}

impl Asked {
    /// In a session that the other side has opened.
    pub(crate) fn new(
        asker: &Arc<Asker>,
        id: u64,
        is_cancelled: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        let is_cancelled = Arc::new(is_cancelled);
        Self { asker: Arc::clone(asker), id, _opened: None, is_cancelled }
    }

    fn call(&self, question: &Message) -> Result<Call, Error> {
        self.asker.call(question, &self.is_cancelled)
    }
}

impl Source for Asked {
    fn is_local(&self) -> bool {
        false
    }

    fn details(&mut self, path: &Path) -> Result<Details, Error> {
        let question = Message::Lstat { session: self.id, path: path.to_owned() };
        let Message::Stated(details) = self.call(&question)?.next()? else {
            return Err(not_understood());
        };
        Ok(details)
    }

    fn list(&mut self, path: &Path) -> Result<Vec<Item>, Error> {
        let call = self.call(&Message::List { session: self.id, path: path.to_owned() })?;
        let mut names: HashSet<OsString> = HashSet::new();
        let mut items = Vec::new();
        loop {
            let Message::Listing { entries, is_last } = call.next()? else {
                return Err(not_understood());
            };
            for (name, details) in entries {
                // Each part has each name once; this is for all of them together.
                if !names.insert(name.clone()) {
                    let text = "The other machine listed a name twice";
                    return Err(Error::new(Kind::InvalidData, text));
                }
                items.push(Item { name, details: Some(details) });
            }
            if items.len() > NAMES_MAX {
                return Err(not_understood());
            }
            if is_last {
                return Ok(items);
            }
        }
    }

    fn open(&mut self, path: &Path) -> Result<Box<dyn SourceFile>, Error> {
        let (session, path) = (self.id, path.to_owned());
        let call = self.call(&Message::Read { session, path, credit: WINDOW })?;
        Ok(Box::new(AskedFile { call, chunk: Vec::new(), at: 0, taken: 0, end: None }))
    }

    fn remove(&mut self, path: &Path) -> Result<(), Error> {
        let question = Message::Remove { session: self.id, path: path.to_owned() };
        let Message::Removed = self.call(&question)?.next()? else {
            return Err(not_understood());
        };
        Ok(())
    }

    fn resolve(&mut self, path: &Path) -> Result<PathBuf, Error> {
        let Message::Resolved(path) = self.call(&Message::Resolve(path.to_owned()))?.next()? else {
            return Err(not_understood());
        };
        Ok(path)
    }
}

/// How reading a file ended.
#[derive(Clone, Copy, Debug)]
enum End {
    /// It is as it was all the time.
    Whole(Token),
    /// It changed, or couldn't be read.
    Broken,
}

/// A file that the other side is sending.
struct AskedFile {
    call: Call,
    chunk: Vec<u8>,
    /// How much of the chunk was read.
    at: usize,
    /// Bytes read since the other side was last allowed more.
    taken: u32,
    end: Option<End>,
}

impl AskedFile {
    /// Waits for the next chunk; `false` at the end.
    fn receive(&mut self) -> Result<bool, Error> {
        if self.end.is_some() {
            return Ok(false);
        }
        let answer = self.call.next().inspect_err(|why| {
            // It has stopped sending; but a cancelled one hasn't been told yet.
            if why.kind != Kind::Cancelled {
                self.end = Some(End::Broken);
            }
        })?;
        if let Message::Data(chunk) = answer {
            (self.chunk, self.at) = (chunk, 0);
            return Ok(true);
        }
        let Message::End { has_changed, was_read } = answer else {
            return Err(not_understood());
        };
        if has_changed {
            self.end = Some(End::Broken);
            return Err(Error::new(Kind::Failed, "It changed while it was being copied"));
        }
        self.end = Some(End::Whole(was_read));
        Ok(false)
    }
}

impl SourceFile for AskedFile {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, Error> {
        while self.at >= self.chunk.len() {
            if !self.receive()? {
                return Ok(0);
            }
        }
        let left = self.chunk.get(self.at..).unwrap_or_default();
        let size = left.len().min(buf.len());
        if let (Some(to), Some(from)) = (buf.get_mut(..size), left.get(..size)) {
            to.copy_from_slice(from);
        }
        self.at = self.at.saturating_add(size);
        self.taken = self.taken.saturating_add(u32::try_from(size).unwrap_or(u32::MAX));
        if self.taken >= WINDOW / 2 {
            self.call.say(&Message::Credit(self.taken))?;
            self.taken = 0;
        }
        Ok(size)
    }

    fn fd(&self) -> Option<BorrowedFd<'_>> {
        None
    }

    fn state(&self) -> Option<Token> {
        match self.end {
            Some(End::Whole(token)) => Some(token),
            Some(End::Broken) | None => None,
        }
    }
}

impl Drop for AskedFile {
    fn drop(&mut self) {
        if self.end.is_none() {
            // It has no name or path, so it can be said.
            self.call.say(&Message::Cancel).unwrap_or_default();
        }
    }
}
