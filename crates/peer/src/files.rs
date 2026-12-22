//! Answering for this machine's files.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;

use base::{Error, GitFile, Kind, Listed, Type, lock};
use fs::{Local, Source};
use proto::{DATA_MAX, Malformed, Message};
use watch::git::Git;

use crate::Outbox;

/// Questions answered at once.
const TASKS_MAX: usize = 16;
/// Sessions open at once.
const SESSIONS_MAX: usize = 1024;
/// Entries of a folder that are held before they are handed over.
const LIST_PART: usize = 1000;
/// The most bytes that may be allowed at once.
const CREDIT_MAX: u64 = 4 << 32;

/// What the other side sees while one of its operations lasts.
#[derive(Debug, Default)]
struct Session {
    /// For a move: how each path was when it was first listed. Only what is still like that may be
    /// deleted, on this machine's own word.
    listed: Option<HashMap<PathBuf, Listed>>,
}

/// A file that is being read.
#[derive(Debug, Default)]
struct Reading {
    state: Mutex<Allowed>,
    has_changed: Condvar,
}

#[derive(Debug, Default)]
struct Allowed {
    /// Bytes that may still be sent.
    credit: u64,
    is_cancelled: bool,
}

impl Reading {
    /// Waits until something may be sent, and says how much; `None` once it was cancelled.
    fn wait(&self) -> Option<usize> {
        let state = lock(&self.state);
        let state = self
            .has_changed
            .wait_while(state, |state| state.credit == 0 && !state.is_cancelled)
            .unwrap_or_else(PoisonError::into_inner);
        let most = usize::try_from(state.credit).unwrap_or(DATA_MAX).min(DATA_MAX);
        (!state.is_cancelled).then_some(most)
    }

    fn change(&self, change: impl FnOnce(&mut Allowed)) {
        change(&mut lock(&self.state));
        self.has_changed.notify_all();
    }
}

#[derive(Debug, Default)]
struct State {
    sessions: HashMap<u64, Session>,
    reads: HashMap<u64, Arc<Reading>>,
    tasks: usize,
    is_ended: bool,
}

/// Answers questions about this machine's files, each on a thread of its own.
#[derive(Debug)]
pub struct Files {
    out: Arc<Outbox>,
    state: Mutex<State>,
}

/// One question. However its thread ends, it is answered, once, and counted out.
struct Task {
    files: Arc<Files>,
    channel: u64,
    is_over: bool,
}

impl Task {
    /// Makes its place free. Before the answer, which may bring the next question at once.
    fn end(&mut self) {
        self.is_over = true;
        let mut state = lock(&self.files.state);
        state.tasks = state.tasks.saturating_sub(1);
        state.reads.remove(&self.channel);
    }

    fn answer(mut self, answer: Result<Option<Message>, Error>) {
        self.end();
        match answer {
            Ok(Some(message)) => self.files.out.answer(self.channel, &message),
            Ok(None) => {}
            Err(why) => self.files.out.answer(self.channel, &Message::Failed(why)),
        }
    }
}

impl Drop for Task {
    fn drop(&mut self) {
        if !self.is_over {
            self.end();
            let why = Error::new(Kind::Failed, "The other machine couldn't work on this");
            self.files.out.answer(self.channel, &Message::Failed(why));
        }
    }
}

impl Files {
    #[must_use]
    pub fn new(out: Arc<Outbox>) -> Self {
        Self { out, state: Mutex::default() }
    }

    /// Opens the session called `id`. `keeps_record`: things may be removed in it.
    ///
    /// # Errors
    /// `Malformed` when there is one of this name, or there are too many.
    pub fn open_session(&self, id: u64, keeps_record: bool) -> Result<(), Malformed> {
        let mut state = lock(&self.state);
        if state.sessions.len() >= SESSIONS_MAX {
            return Err(Malformed);
        }
        match state.sessions.entry(id) {
            Entry::Occupied(_) => Err(Malformed),
            Entry::Vacant(place) => {
                place.insert(Session { listed: keeps_record.then(HashMap::new) });
                Ok(())
            }
        }
    }

    pub fn close_session(&self, id: u64) {
        lock(&self.state).sessions.remove(&id);
    }

    /// Does `work` on a thread of its own, if `may` finds nothing against it.
    fn start(
        self: &Arc<Self>,
        channel: u64,
        may: impl FnOnce(&mut State) -> Result<(), Error>,
        work: impl FnOnce(&Self) -> Result<Option<Message>, Error> + Send + 'static,
    ) {
        let mut state = lock(&self.state);
        let refused = if state.is_ended || state.tasks >= TASKS_MAX {
            Err(Error::new(Kind::Busy, "Too many requests at once"))
        } else {
            may(&mut state)
        };
        if let Err(why) = refused {
            drop(state);
            self.out.answer(channel, &Message::Failed(why));
            return;
        }
        state.tasks = state.tasks.saturating_add(1);
        drop(state);
        let task = Task { files: Arc::clone(self), channel, is_over: false };
        let thread = thread::Builder::new().name("answer".to_owned());
        let started = thread.spawn(move || {
            let answer = work(&task.files);
            task.answer(answer);
        });
        // Without a thread, the task has been dropped, and so answered.
        drop(started);
    }

    /// For questions that belong to a session.
    fn in_session(id: u64) -> impl FnOnce(&mut State) -> Result<(), Error> {
        move |state| match state.sessions.get(&id) {
            Some(_) => Ok(()),
            None => Err(Error::new(Kind::Failed, "Not a session of this machine")),
        }
    }

    /// Remembers how things were, if the session is a move's. The first time counts: a copy lists a
    /// folder twice, and what changed in between must be kept.
    fn remember(&self, session: u64, seen: impl Iterator<Item = (PathBuf, Listed)>) {
        let mut state = lock(&self.state);
        let session = state.sessions.get_mut(&session);
        if let Some(listed) = session.and_then(|session| session.listed.as_mut()) {
            for (path, was) in seen {
                listed.entry(path).or_insert(was);
            }
        }
    }

    /// What is in a folder.
    pub fn list(self: &Arc<Self>, channel: u64, session: u64, path: PathBuf) {
        self.start(channel, Self::in_session(session), move |files| {
            let mut before = None;
            fs::list_in_parts(&path, LIST_PART, &mut |entries| {
                let seen = entries.iter().map(|(name, of)| (path.join(name), of.listed()));
                files.remember(session, seen);
                // Each waits for the next, because the last one is marked.
                if let Some(entries) = before.replace(entries) {
                    let part = Message::Listing { entries, is_last: false };
                    files.out.answer_in_turn(channel, &part, || !files.is_ended());
                }
            })?;
            let entries = before.unwrap_or_default();
            Ok(Some(Message::Listing { entries, is_last: true }))
        });
    }

    /// One file's details, a link not followed.
    pub fn details(self: &Arc<Self>, channel: u64, session: u64, path: PathBuf) {
        self.start(channel, Self::in_session(session), move |files| {
            let details = fs::details(&path)?;
            files.remember(session, std::iter::once((path, details.listed())));
            Ok(Some(Message::Stated(details)))
        });
    }

    /// A file's contents, as fast as the other side allows.
    ///
    /// # Errors
    /// `Malformed` when this channel is in use.
    pub fn read(
        self: &Arc<Self>,
        channel: u64,
        session: u64,
        path: PathBuf,
        credit: u32,
    ) -> Result<(), Malformed> {
        if channel == 0 || lock(&self.state).reads.contains_key(&channel) {
            return Err(Malformed);
        }
        let reading = Arc::new(Reading::default());
        reading.change(|allowed| allowed.credit = u64::from(credit));
        let known = Arc::clone(&reading);
        let may = move |state: &mut State| {
            Self::in_session(session)(state)?;
            state.reads.insert(channel, known);
            Ok(())
        };
        self.start(channel, may, move |files| {
            let mut file = Local.open(&path)?;
            let mut buffer = vec![0; DATA_MAX];
            while let Some(most) = reading.wait() {
                let size = file.read(buffer.get_mut(..most).unwrap_or_default())?;
                if size == 0 {
                    let was_read = file.state();
                    let has_changed = was_read.is_none();
                    let was_read = was_read.unwrap_or_default();
                    return Ok(Some(Message::End { has_changed, was_read }));
                }
                let used = u64::try_from(size).unwrap_or_default();
                reading.change(|allowed| allowed.credit = allowed.credit.saturating_sub(used));
                files.out.put_data(channel, buffer.get(..size).unwrap_or_default())?;
            }
            Ok(None) // cancelled: nothing more to say
        });
        Ok(())
    }

    fn change_read(&self, channel: u64, change: impl FnOnce(&mut Allowed)) {
        let reading = lock(&self.state).reads.get(&channel).cloned();
        // One that has ended needs nothing.
        if let Some(reading) = reading {
            reading.change(change);
        }
    }

    /// So many more bytes of a file may be sent.
    pub fn allow(&self, channel: u64, bytes: u32) {
        self.change_read(channel, |allowed| {
            allowed.credit = allowed.credit.saturating_add(u64::from(bytes)).min(CREDIT_MAX);
        });
    }

    /// No more of this file.
    pub fn cancel(&self, channel: u64) {
        self.change_read(channel, |allowed| allowed.is_cancelled = true);
    }

    /// Deletes what a move has copied, where it is still as it was listed.
    pub fn remove(self: &Arc<Self>, channel: u64, session: u64, path: PathBuf) {
        let is_root = path.parent().is_none();
        let may = move |state: &mut State| {
            Self::in_session(session)(state)?;
            let keeps_record = state.sessions.get(&session).is_some_and(|of| of.listed.is_some());
            let refused = |text| Err(Error::new(Kind::PermissionDenied, text));
            match (keeps_record, is_root) {
                (false, _) => refused("Only what a move copied can be removed"),
                (true, true) => refused("That can't be removed"),
                (true, false) => Ok(()),
            }
        };
        self.start(channel, may, move |files| {
            fs::remove_unchanged(&path, &mut |path, now| {
                let state = lock(&files.state);
                let listed = state.sessions.get(&session).and_then(|of| of.listed.as_ref());
                listed.and_then(|listed| listed.get(path)).is_some_and(|was| was.is_unchanged(now))
            })?;
            Ok(Some(Message::Removed))
        });
    }

    /// What Properties shows.
    pub fn info(self: &Arc<Self>, channel: u64, path: PathBuf) {
        self.start(
            channel,
            |_| Ok(()),
            move |_| {
                let mut info = fs::info(&path)?;
                info.owner = programs::user_name(info.uid);
                info.group = programs::group_name(info.gid);
                info.git = git_of(&path, &info);
                Ok(Some(Message::Info(info)))
            },
        );
    }

    /// Where a path leads, links and all.
    pub fn resolve(self: &Arc<Self>, channel: u64, path: PathBuf) {
        self.start(
            channel,
            |_| Ok(()),
            move |_| Ok(Some(Message::Resolved(Local.resolve(&path)?))),
        );
    }

    fn is_ended(&self) -> bool {
        lock(&self.state).is_ended
    }

    /// The other side is gone: nothing new is started, and what sends files stops.
    pub fn end(&self) {
        let mut state = lock(&self.state);
        state.is_ended = true;
        for reading in state.reads.values() {
            reading.change(|allowed| allowed.is_cancelled = true);
        }
    }
}

fn git_of(path: &Path, info: &base::Info) -> Option<GitFile> {
    let mode = base::Details { mode: info.mode, ..base::Details::default() };
    Git::default().of_file(path, mode.kind() == Type::Folder && !info.dangling)
}
