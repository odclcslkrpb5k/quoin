//! Files of other machines that are edited here, and how what is saved goes back.
//!
//! Each is a copy in the cache (record.rs) that some program has opened. While that program uses it:
//!
//! - It is looked at every second. Once it has changed and then stayed the same for one more look,
//!   the program has finished saving, and it is sent. It replaces the file there only if that is still
//!   as it was when it was fetched or last written; otherwise the user is asked.
//! - It is only ever sent to the machine it came from, by what that machine and user call themselves.
//! - Without a connection it waits, and tries again.
//!
//! Whether the program still uses it is judged by its processes (usage.rs). Quoin goes on without a
//! window until none is used any more. If it ends before, nothing is lost: a copy that was saved and
//! not sent is offered the next time.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use base::{Choice, Error, Kind, Token, lock, to_name};
use logic::Place;

use crate::connection::{Met, State};
use crate::job::{Done, Fetched, Job, Report, Task, Tools};
use crate::record::{Lock, Record, Store, Unsent, make_read_only};
use crate::usage::{Usage, Wanted, is_generic, look};

/// How long things may take.
#[derive(Clone, Copy, Debug)]
pub struct Patience {
    /// Between two looks at the copies.
    pub look: Duration,
    /// Between two looks at the processes.
    pub survey: Duration,
    /// For a program to be seen after it was started: some take a while, and some hand the file to
    /// one that runs already.
    pub start: Duration,
    /// The same, for a copy that was dropped on a program, which runs already.
    pub drop: Duration,
    /// After the last window closed, for a copy whose program was never seen.
    pub unseen: Duration,
    /// After the program has gone, for what couldn't be sent.
    pub unsent: Duration,
    /// Between two tries without a connection: this at first, then twice as long each time.
    pub retry: Duration,
    pub retry_max: Duration,
    /// For copies that nobody needs any more, before they are deleted.
    pub keep: Duration,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            look: Duration::from_secs(1),
            survey: Duration::from_secs(5),
            start: Duration::from_mins(1),
            drop: Duration::from_secs(20),
            unseen: Duration::from_mins(10),
            unsent: Duration::from_mins(30),
            retry: Duration::from_secs(2),
            retry_max: Duration::from_mins(1),
            keep: Duration::from_hours(7 * 24),
        }
    }
}

/// A file that is edited here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edited {
    /// Its own number, for as long as this Quoin runs.
    pub id: u64,
    pub name: OsString,
    /// The program, for people. Empty if unknown.
    pub app: String,
    /// The copy here.
    pub copy: PathBuf,
    /// Where it is there, as it was opened: maybe a link.
    pub asked: Place,
    /// The file itself.
    pub real: Place,
}

impl Edited {
    fn host(&self) -> &str {
        self.real.host().map(logic::Host::as_str).unwrap_or_default()
    }

    /// `notes.txt on ws (Mousepad)`, for the list of what is open.
    #[must_use]
    pub fn label(&self) -> String {
        let name = shown(&self.name);
        let app = if self.app.is_empty() { String::new() } else { format!(" ({})", self.app) };
        format!("{name} on {}{app}", self.host())
    }
}

fn shown(name: &OsStr) -> String {
    to_name(name.as_encoded_bytes())
}

/// How it goes with what was saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Saving {
    /// There is no connection. It will be tried again.
    Waits,
    Sends,
    /// It changed there: the user has to say what to do.
    Asks,
    /// It is there; under another name, if both were to be kept.
    Saved(Option<OsString>),
    /// The user decided against it. The copy stays.
    Declined,
    Failed(Error),
    /// Another machine or user answers under that name now. Nothing is sent to it.
    Refused(Arc<Met>),
}

/// How much a notification matters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub text: String,
    /// It may go away by itself.
    pub is_passing: bool,
}

impl Saving {
    /// For the status bar. `time` is now, as people read it.
    #[must_use]
    pub fn status(&self, file: &Edited, time: &str) -> String {
        let (name, host) = (shown(&file.name), file.host());
        match self {
            Self::Waits => format!("Waiting for {host} to save {name} there"),
            Self::Sends => format!("Saving {name} to {host}…"),
            Self::Asks => self.title(file),
            Self::Saved(_) => format!("{} at {time}", self.title(file)),
            Self::Declined => format!("Not uploaded: {name} (your copy stays here)"),
            Self::Failed(why) => format!("{}: {}", self.title(file), why.text),
            Self::Refused(_) => {
                format!("Not uploaded: {name} ({host} is a different machine now)")
            }
        }
    }

    fn title(&self, file: &Edited) -> String {
        let (name, host) = (shown(&file.name), file.host());
        match self {
            Self::Waits | Self::Sends | Self::Declined => String::new(),
            Self::Asks => format!("Saving “{name}” to {host} needs you"),
            Self::Saved(None) => format!("Saved {name} to {host}"),
            Self::Saved(Some(other)) => format!("Saved {name} to {host} as “{}”", shown(other)),
            Self::Failed(_) => format!("Couldn't save {name} to {host}"),
            Self::Refused(_) => format!("Not uploading {name}"),
        }
    }

    /// For the desktop, when no window of Quoin's is in use.
    #[must_use]
    pub fn notice(&self, file: &Edited) -> Option<Notice> {
        let host = file.host();
        let (text, is_passing) = match self {
            Self::Waits | Self::Sends | Self::Declined => return None,
            Self::Saved(_) => (String::new(), true),
            Self::Asks => {
                let text = "It changed there since you opened it. Quoin asks what to do.";
                (text.to_owned(), false)
            }
            Self::Failed(why) => (why.text.clone(), false),
            Self::Refused(met) => {
                let text = format!(
                    "“{}” came from {host}, but {host} now answers as a different machine or user \
                     ({}, uid {}). Your copy stays here, and Quoin offers it again when it next \
                     starts.",
                    shown(&file.name),
                    met.hello.machine,
                    met.hello.uid
                );
                (text, false)
            }
        };
        Some(Notice { title: self.title(file), text, is_passing })
    }
}

/// What there is to tell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditNews {
    /// [`Edits::list`] has changed.
    Changed,
    Saving(Edited, Saving),
    /// The job that sends one. Its question is answered with [`Edits::answer`].
    Report(Edited, Report),
    /// An earlier Quoin left these: saved, and never sent. [`Edits::settle`] says what to do.
    Unsent(Vec<Edited>),
    /// The last window has closed, and these are still used: Quoin goes on for them.
    GoesOn(Vec<Edited>),
}

/// What to do with copies that were never sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Settle {
    /// Send them, but ask where the file there has changed.
    Send,
    /// Leave them, and don't offer them again.
    Discard,
    /// Leave them, and offer them the next time.
    Later,
}

/// How a copy came to its program.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Opener {
    /// Its name, for people. Empty if unknown.
    pub name: String,
    /// The name of the program's file, to find its process.
    pub program: Option<OsString>,
    /// The copy was dropped on something, which can't be known.
    pub is_drop: bool,
}

enum Order {
    Watch(Box<Edit>),
    Launched(u64, u32),
    /// Its copy goes to a program once more: this one, if it is known.
    Again(u64, Option<OsString>),
    Windows(bool),
    Answer(u64, Choice),
    Cancel(u64),
    Report(u64, Report),
    Settle(Settle),
    End,
}

type Tell = Box<dyn Fn(EditNews) + Send>;

/// All of them. Once this is dropped, nothing is watched or told any more, and another Quoin may have
/// the copies; what is being sent goes on.
pub struct Edits {
    orders: Sender<Order>,
    thread: Option<thread::JoinHandle<()>>,
    store: Store,
    list: Arc<Mutex<Vec<Edited>>>,
    /// The number of the next one.
    next: std::sync::atomic::AtomicU64,
}

impl fmt::Debug for Edits {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Edits").field("list", &self.list).finish_non_exhaustive()
    }
}

impl Edits {
    /// Starts with what an earlier Quoin left. `tell` hears the news on a thread of its own.
    ///
    /// # Errors
    /// When the system has no room for a thread.
    pub fn start(
        tools: &Tools,
        patience: Patience,
        tell: impl Fn(EditNews) + Send + 'static,
    ) -> Result<Self, Error> {
        let (orders, inbox) = channel();
        let list = Arc::new(Mutex::default());
        let store = Store::new(&tools.cache);
        let next = std::sync::atomic::AtomicU64::new(1);
        let watcher = Watcher {
            tools: tools.clone(),
            patience,
            tell: Box::new(tell),
            store: store.clone(),
            list: Arc::clone(&list),
            orders: orders.clone(),
            edits: Vec::new(),
            offered: Vec::new(),
            offered_id: FIRST_OFFERED,
            windows_gone: None,
            notice_due: false,
            surveyed: None,
        };
        let thread = thread::Builder::new().name("edits".to_owned());
        let thread =
            thread.spawn(move || watcher.run(&inbox)).map_err(|why| crate::system(&why))?;
        Ok(Self { orders, thread: Some(thread), store, list, next })
    }

    /// Those that are watched.
    #[must_use]
    pub fn list(&self) -> Vec<Edited> {
        lock(&self.list).clone()
    }

    /// The copy of a file, if it is edited here: two of them would overwrite each other.
    #[must_use]
    pub fn copy_of(&self, place: &Place) -> Option<PathBuf> {
        let list = lock(&self.list);
        let edited = list.iter().find(|of| of.asked == *place || of.real == *place)?;
        Some(edited.copy.clone())
    }

    /// The same, for a copy that goes to a program once more, and its number for [`Self::launched`].
    #[must_use]
    pub fn open_again(&self, place: &Place, opener: Opener) -> Option<(u64, PathBuf)> {
        let list = lock(&self.list);
        let edited = list.iter().find(|of| of.asked == *place || of.real == *place)?;
        self.order(Order::Again(edited.id, opener.program.filter(|name| !is_generic(name))));
        Some((edited.id, edited.copy.clone()))
    }

    /// The names in a folder that are edited here, to mark them.
    #[must_use]
    pub fn names_in(&self, folder: &Place) -> HashSet<OsString> {
        let list = lock(&self.list);
        let places = list.iter().flat_map(|of| [&of.asked, &of.real]);
        let inside = places.filter(|place| place.is_child_of(folder));
        inside.map(|place| place.name().to_owned()).collect()
    }

    /// A folder for one copy, to fetch it into.
    ///
    /// # Errors
    /// What the system says.
    pub fn new_folder(&self) -> Result<PathBuf, Error> {
        self.store.new_folder()
    }

    /// Watches a copy that was `fetched` from `asked` into a folder of [`Self::new_folder`], and gives
    /// its number. None if that can't be: then the copy is made read-only, as nothing that is saved in
    /// it would go anywhere.
    pub fn watch(&self, asked: &Place, fetched: &Fetched, opener: Opener) -> Option<u64> {
        let id = self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let edit = self.new_edit(id, asked, fetched, opener);
        let Some(edit) = edit else {
            // Then it can be written to, and that is lost: but the program that has it says so.
            drop(make_read_only(&fetched.here));
            return None;
        };
        // At once, so that it isn't fetched again meanwhile.
        lock(&self.list).push(edit.edited.clone());
        self.orders.send(Order::Watch(Box::new(edit))).ok()?;
        Some(id)
    }

    fn new_edit(&self, id: u64, asked: &Place, of: &Fetched, opener: Opener) -> Option<Edit> {
        let met = of.met.as_ref()?;
        let folder = of.here.parent()?;
        let record = Record {
            id: folder.file_name()?.to_str()?.to_owned(),
            name: of.here.file_name()?.to_owned(),
            real: of.there.clone(),
            machine: met.hello.machine.clone(),
            uid: met.hello.uid,
            app: opener.name,
            base: of.was_read,
            synced: fs::details(&of.here).ok()?.token(),
            is_declined: false,
        };
        // Only a folder of ours: what is in there is deleted some day.
        if self.store.copy(&record) != of.here {
            return None;
        }
        let lock = self.store.lock(&record.id)?;
        self.store.save(&record).ok()?;
        let program = opener.program.filter(|name| !is_generic(name));
        Some(Edit {
            program,
            origin: if opener.is_drop { Origin::Dropped } else { Origin::Opened },
            ..Edit::new(id, &self.store, record, lock, asked.clone())
        })
    }

    /// The program for `id` was started as this process.
    pub fn launched(&self, id: u64, process: u32) {
        self.order(Order::Launched(id, process));
    }

    /// Is any window open? With the last one, those whose program is never seen end after a while.
    pub fn set_windows(&self, are_open: bool) {
        self.order(Order::Windows(are_open));
    }

    /// Answers the question of the job that sends `id`.
    pub fn answer(&self, id: u64, choice: Choice) {
        self.order(Order::Answer(id, choice));
    }

    /// Stops sending `id`, until it is saved again.
    pub fn cancel(&self, id: u64) {
        self.order(Order::Cancel(id));
    }

    /// The answer to [`EditNews::Unsent`].
    pub fn settle(&self, how: Settle) {
        self.order(Order::Settle(how));
    }

    fn order(&self, order: Order) {
        // Without its thread, there is nothing left to order.
        drop(self.orders.send(order));
    }
}

impl Drop for Edits {
    fn drop(&mut self) {
        self.order(Order::End);
        // At most one look. It can't wait for itself, if it was told to drop this.
        let thread = self.thread.take();
        if let Some(thread) = thread.filter(|of| of.thread().id() != thread::current().id()) {
            drop(thread.join()); // a panic there has ended it as well
        }
    }
}

/// Numbers for what an earlier Quoin left: far from the others, which are counted from 1.
const FIRST_OFFERED: u64 = 1 << 32;
/// Looks at the processes without any sign, before a file that was used counts as closed: a program
/// may let go of it for a moment while it saves. As many before a program that was never seen counts as
/// ended: it may be handing the file to another.
const LOOKS: u32 = 2;

/// The program that has a copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Program {
    /// Started, and not seen yet.
    Starting,
    Running,
    /// Seen, and then no longer.
    Gone(Instant),
    /// Not seen in time.
    Unseen,
}

/// How a copy came to be watched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    /// It was opened with a program.
    Opened,
    /// It was dropped on something.
    Dropped,
    /// An earlier Quoin left it: it is watched until it is sent.
    Left,
}

/// One copy.
struct Edit {
    edited: Edited,
    record: Record,
    /// Nobody else may watch it.
    _lock: Lock,
    started: Instant,
    program: Option<OsString>,
    process: Option<u32>,
    /// What was started for it, also when that has ended.
    launched: Option<u32>,
    /// Looks since nothing of that was left.
    ended_looks: u32,
    origin: Origin,
    state: Program,
    /// Another process was seen to use the copy itself: from then on, only that counts.
    was_used: bool,
    unused_looks: u32,
    /// The copy, changed, at the last look.
    seen: Option<Token>,
    /// What is being sent.
    sending: Option<(Job, Token)>,
    /// What couldn't be sent. It isn't tried again until it is saved again.
    failed: Option<Token>,
    /// When to try again, and how long to wait after that.
    retry: Option<(Instant, Duration)>,
    /// Another machine answers.
    is_refused: bool,
}

impl Edit {
    fn new(id: u64, store: &Store, record: Record, lock: Lock, asked: Place) -> Self {
        let edited = Edited {
            id,
            name: record.name.clone(),
            app: record.app.clone(),
            copy: store.copy(&record),
            asked,
            real: record.real.clone(),
        };
        Self {
            edited,
            record,
            _lock: lock,
            started: Instant::now(),
            program: None,
            process: None,
            launched: None,
            ended_looks: 0,
            origin: Origin::Opened,
            state: Program::Starting,
            was_used: false,
            unused_looks: 0,
            seen: None,
            sending: None,
            failed: None,
            retry: None,
            is_refused: false,
        }
    }

    /// Does its program run? `is_fresh`: this look is newer than the last window, so one is enough.
    fn runs(&mut self, usage: &Usage, is_fresh: bool) -> bool {
        if usage.used.contains(&self.edited.id) {
            self.was_used = true;
            self.unused_looks = 0;
            return true;
        }
        if self.was_used {
            self.unused_looks = self.unused_looks.saturating_add(1);
            return !is_fresh && self.unused_looks < LOOKS;
        }
        if let Some(process) = self.process {
            if let Some(program) = usage.program(process) {
                // What the launcher has become, if it wasn't known.
                let tells = !program.is_empty() && !is_generic(program);
                self.program = self.program.take().or_else(|| tells.then(|| program.to_owned()));
                return true;
            }
            self.process = None;
        }
        self.program.as_ref().is_some_and(|program| usage.runs(program))
    }

    /// Has all that could have the copy ended? Only if it is known what was started, and nothing of it is
    /// left: no process, none that it started, and none of that name, which it may have handed the file to.
    fn has_ended(&self, usage: &Usage) -> bool {
        let is_left = |process| usage.has_group(process);
        !usage.used.contains(&self.edited.id)
            && self.launched.is_some_and(|process| !is_left(process))
            && self.program.as_ref().is_some_and(|program| !usage.runs(program))
    }

    /// Its copy goes to a program once more.
    fn restart(&mut self, program: Option<OsString>) {
        self.launched = None;
        self.ended_looks = 0;
        if self.state != Program::Running {
            self.state = Program::Starting;
            self.started = Instant::now();
            self.program = program;
            self.process = None;
            self.was_used = false;
            self.unused_looks = 0;
        }
    }

    fn judge(&mut self, usage: &Usage, is_fresh: bool, patience: &Patience, now: Instant) {
        let runs = self.runs(usage, is_fresh);
        self.ended_looks =
            if self.has_ended(usage) { self.ended_looks.saturating_add(1) } else { 0 };
        let is_drop = self.origin == Origin::Dropped;
        let grace = if is_drop { patience.drop } else { patience.start };
        self.state = match self.state {
            Program::Starting if runs => Program::Running,
            Program::Starting if now.saturating_duration_since(self.started) < grace => return,
            // Whatever took it, a browser or the desktop, has read it and is done.
            Program::Starting if is_drop => Program::Gone(now),
            Program::Starting => Program::Unseen,
            Program::Running if !runs => Program::Gone(now),
            Program::Unseen if usage.used.contains(&self.edited.id) => Program::Running,
            Program::Running | Program::Gone(_) | Program::Unseen => return,
        };
    }

    /// Is there nothing more to wait for?
    fn is_over(&self, store: &Store, patience: &Patience, windows: Option<Instant>) -> bool {
        if self.sending.is_some() {
            return false;
        }
        let is_settled = self.is_refused || store.changed(&self.record).is_none();
        if self.origin == Origin::Left {
            return is_settled || self.failed.is_some();
        }
        // Closed before it was ever seen. With a window open there is time, and a save would still go back.
        let was_missed = windows.is_some() && is_settled && self.ended_looks >= LOOKS;
        match self.state {
            Program::Starting | Program::Unseen if was_missed => true,
            Program::Starting | Program::Running => false,
            Program::Gone(since) => is_settled || since.elapsed() >= patience.unsent,
            Program::Unseen => windows.is_some_and(|since| since.elapsed() >= patience.unseen),
        }
    }
}

/// The thread that watches.
struct Watcher {
    tools: Tools,
    patience: Patience,
    tell: Tell,
    store: Store,
    list: Arc<Mutex<Vec<Edited>>>,
    /// To itself, from the jobs it starts.
    orders: Sender<Order>,
    edits: Vec<Edit>,
    /// Left by an earlier Quoin, until it is known what to do with them.
    offered: Vec<Unsent>,
    offered_id: u64,
    /// When the last window closed, if none is open.
    windows_gone: Option<Instant>,
    /// Once it is known whether any is still used, say that Quoin goes on.
    notice_due: bool,
    surveyed: Option<Instant>,
}

impl Watcher {
    fn run(mut self, inbox: &Receiver<Order>) {
        self.offer();
        let mut looked = Instant::now();
        loop {
            // With nothing to look at, it sleeps until there is.
            let order = if self.edits.is_empty() {
                inbox.recv().map_err(|_nobody| RecvTimeoutError::Disconnected)
            } else {
                inbox.recv_timeout(self.patience.look.saturating_sub(looked.elapsed()))
            };
            match order {
                Ok(Order::End) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(order) => self.obey(order),
                Err(RecvTimeoutError::Timeout) => {}
            }
            // Also when one order follows the other, as with the progress of a large file.
            if looked.elapsed() >= self.patience.look {
                self.look();
                looked = Instant::now();
            }
        }
    }

    fn offer(&mut self) {
        self.offered = self.store.left_behind(self.patience.keep);
        if self.offered.is_empty() {
            return;
        }
        let edited = |(at, (record, _)): (u64, &Unsent)| Edited {
            id: at,
            name: record.name.clone(),
            app: record.app.clone(),
            copy: self.store.copy(record),
            asked: record.real.clone(),
            real: record.real.clone(),
        };
        let unsent = (self.offered_id..).zip(&self.offered).map(edited).collect();
        (self.tell)(EditNews::Unsent(unsent));
    }

    fn find(&mut self, id: u64) -> Option<&mut Edit> {
        self.edits.iter_mut().find(|edit| edit.edited.id == id)
    }

    fn obey(&mut self, order: Order) {
        match order {
            Order::Watch(edit) => {
                self.edits.push(*edit); // it is in the list already
                (self.tell)(EditNews::Changed);
            }
            Order::Launched(id, process) => {
                if let Some(edit) = self.find(id) {
                    edit.process = Some(process);
                    edit.launched = Some(process);
                    edit.ended_looks = 0;
                }
            }
            Order::Again(id, program) => {
                if let Some(edit) = self.find(id) {
                    edit.restart(program);
                }
            }
            Order::Windows(true) => {
                self.windows_gone = None;
                self.notice_due = false;
            }
            Order::Windows(false) => {
                self.windows_gone = Some(Instant::now());
                self.notice_due = !self.edits.is_empty();
                self.look();
            }
            Order::Answer(id, choice) => {
                if let Some((job, _)) = self.find(id).and_then(|edit| edit.sending.as_ref()) {
                    job.answer(choice, false);
                }
            }
            Order::Cancel(id) => {
                if let Some((job, _)) = self.find(id).and_then(|edit| edit.sending.as_ref()) {
                    job.cancel();
                }
            }
            Order::Report(id, report) => self.report(id, report),
            Order::Settle(how) => self.settle(how),
            Order::End => {}
        }
    }

    fn settle(&mut self, how: Settle) {
        for (mut record, lock) in std::mem::take(&mut self.offered) {
            let id = self.offered_id;
            self.offered_id = id.saturating_add(1);
            match how {
                Settle::Send => {
                    let asked = record.real.clone();
                    let edit = Edit::new(id, &self.store, record, lock, asked);
                    base::lock(&self.list).push(edit.edited.clone());
                    self.edits.push(Edit { origin: Origin::Left, ..edit });
                }
                Settle::Discard => {
                    if let Some(now) = self.store.changed(&record) {
                        record.synced = now;
                        record.is_declined = true;
                        // Else it is offered once more.
                        drop(self.store.save(&record));
                    }
                }
                Settle::Later => {}
            }
        }
        if how == Settle::Send {
            (self.tell)(EditNews::Changed);
        }
    }

    /// Looks at every copy, and at the processes when it is time to.
    fn look(&mut self) {
        let now = Instant::now();
        let mut edits = std::mem::take(&mut self.edits);
        for edit in &mut edits {
            self.look_at(edit, now);
        }
        let is_due = self.surveyed.is_none_or(|last| last.elapsed() >= self.patience.survey)
            || self.notice_due;
        if is_due && !edits.is_empty() {
            let wanted: Vec<_> = edits
                .iter()
                .map(|edit| {
                    Wanted::new(edit.edited.id, self.store.folder(&edit.record), &edit.edited.copy)
                })
                .collect();
            let usage = look(&wanted);
            self.surveyed = Some(now);
            let is_fresh = self.windows_gone.is_some_and(|gone| gone <= now);
            for edit in &mut edits {
                edit.judge(&usage, is_fresh, &self.patience, now);
            }
        }
        let is_over =
            |edit: &mut Edit| edit.is_over(&self.store, &self.patience, self.windows_gone);
        let over: HashSet<u64> = edits.extract_if(.., is_over).map(|edit| edit.edited.id).collect();
        self.edits = edits;
        if !over.is_empty() {
            lock(&self.list).retain(|edited| !over.contains(&edited.id));
            (self.tell)(EditNews::Changed);
        }
        if std::mem::take(&mut self.notice_due) && !self.edits.is_empty() {
            let edited = self.edits.iter().map(|edit| edit.edited.clone()).collect();
            (self.tell)(EditNews::GoesOn(edited));
        }
    }

    fn look_at(&self, edit: &mut Edit, now: Instant) {
        if edit.sending.is_some() || edit.is_refused {
            return;
        }
        let current = self.store.changed(&edit.record);
        let was = std::mem::replace(&mut edit.seen, current);
        let Some(current) = current else { return };
        let is = |other: Option<Token>| other.is_some_and(|other| other.is_same(&current));
        let waits = edit.retry.is_some_and(|(when, _)| now < when);
        if is(was) && !is(edit.failed) && !waits {
            self.send(edit, current, now);
        }
    }

    fn says(&self, edit: &Edit, how: Saving) {
        (self.tell)(EditNews::Saving(edit.edited.clone(), how));
    }

    fn wait(&self, edit: &mut Edit, now: Instant) {
        let last = edit.retry.map_or(Duration::ZERO, |(_, last)| last.saturating_mul(2));
        let wait = last.max(self.patience.retry).min(self.patience.retry_max);
        edit.retry = Some((now.checked_add(wait).unwrap_or(now), wait));
        self.says(edit, Saving::Waits);
    }

    fn send(&self, edit: &mut Edit, current: Token, now: Instant) {
        let record = &edit.record;
        let connection = record.real.host().map(|host| self.tools.machines.connect(host));
        let Some(Ok(State::Ready(met))) = connection.map(|of| of.map(|of| of.state())) else {
            // It connects meanwhile, or tries to.
            self.wait(edit, now);
            return;
        };
        if met.hello.machine != record.machine || met.hello.uid != record.uid {
            edit.is_refused = true;
            self.says(edit, Saving::Refused(met));
            return;
        }
        let task = Task::Upload {
            from: edit.edited.copy.clone(),
            over: record.real.clone(),
            opened: record.base,
        };
        let (orders, id) = (self.orders.clone(), edit.edited.id);
        self.says(edit, Saving::Sends);
        // If nobody watches any more, nobody needs to hear of it.
        let job = Job::start(&self.tools, task, move |report| {
            drop(orders.send(Order::Report(id, report)));
        });
        edit.sending = Some((job, current));
    }

    fn report(&mut self, id: u64, report: Report) {
        let mut edits = std::mem::take(&mut self.edits);
        if let Some(edit) = edits.iter_mut().find(|edit| edit.edited.id == id) {
            if matches!(report, Report::Question(_)) {
                self.says(edit, Saving::Asks);
            }
            (self.tell)(EditNews::Report(edit.edited.clone(), report.clone()));
            if let Report::Finished(done, result) = report {
                self.sent(edit, done, result);
            }
        }
        self.edits = edits;
    }

    fn sent(&self, edit: &mut Edit, done: Done, result: Result<(), Error>) {
        let Some((_, sent)) = edit.sending.take() else { return };
        if let Err(why) = result
            && why.kind != Kind::Cancelled
        {
            // The connection's end says nothing about the file.
            if why.kind == Kind::Closed {
                self.wait(edit, Instant::now());
                return;
            }
            edit.failed = Some(sent);
            self.says(edit, Saving::Failed(why));
            return;
        }
        // Sent, or not wanted: either way this state of it is dealt with.
        edit.failed = None;
        edit.retry = None;
        edit.record.synced = sent;
        edit.record.is_declined = done.uploaded.is_none();
        let mut how = Saving::Declined;
        if let Some(now) = done.uploaded {
            edit.record.base = now;
            let other = done.created.into_iter().next();
            let other = other.filter(|name| *name != edit.record.real.name());
            // Kept beside the other one: from now on, this one is ours.
            if let Some(place) =
                other.as_ref().and_then(|name| edit.record.real.parent().child(name).ok())
            {
                edit.edited.real = place.clone();
                edit.record.real = place;
                if let Some(listed) = lock(&self.list).iter_mut().find(|of| of.id == edit.edited.id)
                {
                    *listed = edit.edited.clone();
                }
                (self.tell)(EditNews::Changed);
            }
            how = Saving::Saved(other);
        }
        // Else it is offered the next time, which does no harm.
        drop(self.store.save(&edit.record));
        self.says(edit, how);
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    /// The number of the copy, the process that was started for it, and its program.
    const ID: u64 = 7;
    const PROCESS: u32 = 4242;
    const VIEWER: &str = "viewer";

    /// A copy in a folder of its own, as if it had just been opened.
    struct Opened {
        cache: PathBuf,
        edit: Edit,
    }

    impl Opened {
        /// `name`: of the test, for its folder.
        fn new(name: &str) -> Self {
            let cache = format!("quoin-edits-{}-{name}", std::process::id());
            let cache = std::env::temp_dir().join(cache);
            let store = Store::new(&cache);
            let folder = store.new_folder().unwrap();
            let copy = folder.join("notes.txt");
            std::fs::write(&copy, "text").unwrap();
            let synced = fs::details(&copy).unwrap().token();
            let host = logic::Host::new("ws").unwrap();
            let real = Place::there(&host, Path::new("/notes.txt")).unwrap();
            let record = Record {
                id: folder.file_name().unwrap().to_str().unwrap().to_owned(),
                name: "notes.txt".into(),
                real: real.clone(),
                machine: "machine".to_owned(),
                uid: 1000,
                app: String::new(),
                base: synced,
                synced,
                is_declined: false,
            };
            let lock = store.lock(&record.id).unwrap();
            Self { cache, edit: Edit::new(ID, &store, record, lock, real) }
        }

        /// Judges it at `now`, with no window closed since.
        fn judge(&mut self, usage: &Usage, now: Instant) -> Program {
            self.edit.judge(usage, false, &Patience::default(), now);
            self.edit.state
        }
    }

    impl Drop for Opened {
        fn drop(&mut self) {
            drop(std::fs::remove_dir_all(&self.cache));
        }
    }

    #[test]
    fn a_used_copy_may_be_let_go_of_for_one_look() {
        let mut opened = Opened::new("looks");
        let (used, unused) = (Usage::found(&[ID], &[]), Usage::found(&[], &[]));
        assert!(opened.edit.runs(&used, false));
        assert!(opened.edit.runs(&unused, false), "it may be saving");
        assert!(!opened.edit.runs(&unused, false), "that was two looks");
        assert!(opened.edit.runs(&used, false), "and there it is again");
        assert!(opened.edit.runs(&unused, false), "which counts from the start");
        assert!(opened.edit.runs(&used, false));
        assert!(!opened.edit.runs(&unused, true), "without a window, one look is enough");
    }

    #[test]
    fn a_launcher_tells_the_program_that_it_becomes() {
        let mut opened = Opened::new("launcher");
        opened.edit.process = Some(PROCESS);
        // "sh" may be anybody's, and "" is one that can't be looked at.
        for (name, known) in
            [("sh", None), ("", None), (VIEWER, Some(VIEWER)), ("cat", Some(VIEWER))]
        {
            assert!(opened.edit.runs(&Usage::found(&[], &[(PROCESS, name)]), false), "{name}");
            assert_eq!(opened.edit.program.as_deref(), known.map(OsStr::new), "{name}");
        }
        // It handed the file to one of the same name, and ended.
        assert!(opened.edit.runs(&Usage::found(&[], &[(1, VIEWER)]), false));
        assert!(!opened.edit.runs(&Usage::found(&[], &[(1, "other")]), false));
    }

    #[test]
    fn a_program_has_its_time_to_be_seen() {
        let mut opened = Opened::new("time");
        let nothing = Usage::found(&[], &[]);
        let started = opened.edit.started;
        let limit = started.checked_add(Patience::default().start).unwrap();
        let before = limit.checked_sub(Duration::from_millis(1)).unwrap();
        assert_eq!(opened.judge(&nothing, before), Program::Starting);
        assert_eq!(opened.judge(&nothing, limit), Program::Unseen);
        // Better late than never; and then it is as with any other.
        assert_eq!(opened.judge(&Usage::found(&[ID], &[]), limit), Program::Running);
        assert_eq!(opened.judge(&nothing, limit), Program::Running);
        assert_eq!(opened.judge(&nothing, limit), Program::Gone(limit));
    }

    #[test]
    fn a_copy_that_is_opened_again_begins_anew_unless_its_program_runs() {
        let mut opened = Opened::new("again");
        let used = Usage::found(&[ID], &[]);
        let now = Instant::now();
        opened.edit.process = Some(PROCESS);
        assert_eq!(opened.judge(&used, now), Program::Running);
        opened.edit.restart(Some("other".into()));
        assert_eq!((opened.edit.state, &opened.edit.program), (Program::Running, &None));
        assert!(opened.edit.was_used && opened.edit.process.is_some());

        opened.edit.state = Program::Gone(now);
        opened.edit.unused_looks = LOOKS;
        opened.edit.launched = Some(PROCESS);
        opened.edit.ended_looks = LOOKS;
        opened.edit.restart(Some("other".into()));
        assert_eq!(opened.edit.state, Program::Starting);
        assert_eq!(opened.edit.program.as_deref(), Some(OsStr::new("other")));
        assert!(opened.edit.started >= now && !opened.edit.was_used);
        assert_eq!((opened.edit.process, opened.edit.launched), (None, None));
        assert_eq!((opened.edit.unused_looks, opened.edit.ended_looks), (0, 0));
    }

    #[test]
    fn the_status_bar_says_how_a_save_went() {
        let opened = Opened::new("words");
        let failed = Error::new(Kind::Failed, "The disk is full");
        for (how, words) in [
            (Saving::Waits, "Waiting for ws to save notes.txt there"),
            (Saving::Sends, "Saving notes.txt to ws\u{2026}"),
            (Saving::Asks, "Saving \u{201c}notes.txt\u{201d} to ws needs you"),
            (Saving::Saved(None), "Saved notes.txt to ws at 9:41"),
            (
                Saving::Saved(Some("notes 2.txt".into())),
                "Saved notes.txt to ws as \u{201c}notes 2.txt\u{201d} at 9:41",
            ),
            (Saving::Declined, "Not uploaded: notes.txt (your copy stays here)"),
            (Saving::Failed(failed), "Couldn't save notes.txt to ws: The disk is full"),
        ] {
            assert_eq!(how.status(&opened.edit.edited, "9:41"), words);
        }
    }

    #[test]
    fn what_was_not_sent_is_kept_for_a_while() {
        let mut opened = Opened::new("unsent");
        let store = Store::new(&opened.cache);
        opened.edit.state = Program::Gone(Instant::now());
        let (long, none) =
            (Patience::default(), Patience { unsent: Duration::ZERO, ..Patience::default() });
        assert!(opened.edit.is_over(&store, &long, None), "nothing was changed");
        std::fs::write(&opened.edit.edited.copy, "longer text").unwrap();
        assert!(!opened.edit.is_over(&store, &long, None));
        assert!(opened.edit.is_over(&store, &none, None));
    }
}
