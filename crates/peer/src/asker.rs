//! Asking the other side for its files, as the source of a copy.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fmt;
use std::os::fd::BorrowedFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base::{Details, Error, Kind, Token, lock};
use fs::{Item, Source, SourceFile};
use proto::{Malformed, Message, SERVER_CHANNEL};

use crate::Outbox;

/// Bytes of a file that may be on the way at once.
const WINDOW: u32 = 1 << 20;
/// How often a waiting thread looks whether it was cancelled.
const LOOK_EVERY: Duration = Duration::from_millis(100);

#[derive(Debug, Default)]
struct Calls {
    /// Where the answers on each channel go.
    open: HashMap<u64, Sender<Message>>,
    /// Why there will be no more of them.
    ended: Option<Error>,
}

/// One side's questions, and who waits for which answer.
#[derive(Debug)]
pub struct Asker {
    out: Arc<Outbox>,
    next: AtomicU64,
    calls: Mutex<Calls>,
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
    )
}

impl Asker {
    /// The server's.
    #[must_use]
    pub fn of_server(out: Arc<Outbox>) -> Self {
        Self { out, next: AtomicU64::new(1), calls: Mutex::default() }
    }

    /// Hands an answer to whoever waits for it. Gives back what nobody here does.
    ///
    /// # Errors
    /// `Malformed` when something else comes on the channel of a question.
    pub fn take(&self, channel: u64, message: Message) -> Result<Option<Message>, Malformed> {
        let calls = lock(&self.calls);
        let Some(call) = calls.open.get(&channel) else { return Ok(Some(message)) };
        if !is_answer(&message) {
            return Err(Malformed);
        }
        // Whoever asked may just be leaving.
        drop(call.send(message));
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
        let channel = self.next.fetch_add(1, Ordering::Relaxed) | SERVER_CHANNEL;
        let mut calls = lock(&self.calls);
        if let Some(why) = &calls.ended {
            return Err(why.clone());
        }
        calls.open.insert(channel, sender);
        drop(calls);
        let is_cancelled = Arc::clone(is_cancelled);
        let call = Call { asker: Arc::clone(self), channel, answers, is_cancelled };
        call.say(question)?;
        Ok(call)
    }
}

/// Asked while waiting for the other side.
type IsCancelled = Arc<dyn Fn() -> bool + Send + Sync>;

/// A question that has been asked.
struct Call {
    asker: Arc<Asker>,
    channel: u64,
    answers: Receiver<Message>,
    is_cancelled: IsCancelled,
}

impl Call {
    fn say(&self, message: &Message) -> Result<(), Error> {
        Ok(self.asker.out.put(self.channel, message)?)
    }

    /// The next answer.
    fn next(&self) -> Result<Message, Error> {
        loop {
            match self.answers.recv_timeout(LOOK_EVERY) {
                Ok(Message::Failed(why)) => return Err(why),
                Ok(answer) => return Ok(answer),
                Err(RecvTimeoutError::Timeout) if (self.is_cancelled)() => {
                    return Err(Error::cancelled());
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    let ended = lock(&self.asker.calls).ended.clone();
                    return Err(ended.unwrap_or_else(not_understood));
                }
            }
        }
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        lock(&self.asker.calls).open.remove(&self.channel);
    }
}

fn not_understood() -> Error {
    let text = "The other machine answered with something Quoin doesn't understand";
    Error::new(Kind::InvalidData, text)
}

/// The other side's files, as one of its sessions lets them be seen.
pub(crate) struct Asked {
    asker: Arc<Asker>,
    session: u64,
    is_cancelled: IsCancelled,
}

impl fmt::Debug for Asked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Asked").field("session", &self.session).finish_non_exhaustive()
    }
}

impl Asked {
    /// In a session that the other side has opened.
    pub(crate) fn new(
        asker: &Arc<Asker>,
        session: u64,
        is_cancelled: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        Self { asker: Arc::clone(asker), session, is_cancelled: Arc::new(is_cancelled) }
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
        let question = Message::Lstat { session: self.session, path: path.to_owned() };
        let Message::Stated(details) = self.call(&question)?.next()? else {
            return Err(not_understood());
        };
        Ok(details)
    }

    fn list(&mut self, path: &Path) -> Result<Vec<Item>, Error> {
        let call = self.call(&Message::List { session: self.session, path: path.to_owned() })?;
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
            if is_last {
                return Ok(items);
            }
        }
    }

    fn open(&mut self, path: &Path) -> Result<Box<dyn SourceFile>, Error> {
        let (session, path) = (self.session, path.to_owned());
        let call = self.call(&Message::Read { session, path, credit: WINDOW })?;
        Ok(Box::new(AskedFile { call, chunk: Vec::new(), at: 0, taken: 0, end: None }))
    }

    fn remove(&mut self, path: &Path) -> Result<(), Error> {
        let question = Message::Remove { session: self.session, path: path.to_owned() };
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
