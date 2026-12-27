//! A connection to quoin-serve on another machine, through the system's ssh (docs/remote-plan.md,
//! section 5): one ssh process, and one thread, which only passes on what comes and what goes.
//!
//! - **It speaks to its own build only.** If that isn't there, or another one answers, it is sent
//!   first, and then tried once more.
//! - **It ends when nothing is heard any more,** whatever ssh or TCP think, and when the machine has
//!   slept: the other side has given up on it by then. An ended one stays ended; the next is new.
//! - **Whatever the server asks is about its jobs for this window,** and only about their files
//!   ([`peer::Files::share`]).

use std::collections::HashMap;
use std::fmt;
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use base::{Error, GitFolder, Info, Kind, Scan, cut, lock, to_shown};
use logic::Host;
use peer::{Asker, Files, Made, Outbox, Session, Shared, Use};
use programs::Talk;
use proto::{FromServer, Hello, Malformed, Message, Work, decode, next_frame, read_greeting};
use rustix::io::Errno;
use watch::Stop;

use crate::clock::{Ticks, time_asleep};
use crate::install::{INSTALLED, script};
use crate::ssh::Ssh;

/// What a shell says of a command that it can't run, and of one that isn't there.
const NOT_RUN: [i32; 2] = [126, 127];
/// The most that is read of what the install script says.
const INSTALL_SAYS_MAX: usize = 64 << 10;
/// The most of ssh's words that are shown, in bytes.
const SHOWN_MAX: usize = 300;
/// The same of what a shell's startup files print.
const NOISE_MAX: usize = 120;
/// How long ssh may take to end by itself.
const GRACE: Duration = Duration::from_secs(2);
/// The most files of a folder whose git state is taken.
const GIT_NAMES_MAX: usize = 4_000_000;
/// What ssh says when a person has to do something once: unlock a key, or say that they know the
/// machine. There is nothing but its words to go by, so they only decide what is offered.
const LOGIN_SIGNS: [&str; 5] = [
    "Permission denied",
    "Host key verification failed",
    "HOST IDENTIFICATION HAS CHANGED",
    "host key",
    "passphrase",
];

/// How long things may take.
#[derive(Clone, Copy, Debug)]
pub struct Times {
    /// Between two signs of life from here. The other side ends after three of them.
    pub ping: Duration,
    /// Without one from there.
    pub silence: Duration,
    /// Until the other side answers at first.
    pub connect: Duration,
    /// Without any use. It ends then.
    pub unused: Duration,
    /// How long this machine has slept until now.
    pub asleep: fn() -> Duration,
}

impl Default for Times {
    fn default() -> Self {
        Self {
            ping: Duration::from_secs(10),
            silence: Duration::from_secs(30),
            connect: Duration::from_secs(30),
            unused: Duration::from_mins(5),
            asleep: time_asleep,
        }
    }
}

/// Who answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Met {
    pub hello: Hello,
    /// It is this very machine, as with "ssh localhost".
    pub is_this_machine: bool,
}

/// Why there is no connection any more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ended {
    /// For the user.
    pub error: Error,
    /// Logging in once, in a terminal, may help.
    pub needs_login: bool,
}

impl From<Error> for Ended {
    fn from(error: Error) -> Self {
        Self { error, needs_login: false }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Connecting,
    Ready(Arc<Met>),
    Ended(Ended),
}

/// News of a folder there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    Scan(Scan),
    /// `None` outside of a work tree.
    Git(Option<GitFolder>),
    /// The connection ended. The last there is.
    Ended(Ended),
}

/// Takes the news of a folder.
type Tell = Arc<dyn Fn(News) + Send + Sync>;

struct Inner {
    state: State,
    watched: HashMap<u64, Tell>,
}

/// What the connection's thread shares with the others.
struct Link {
    host: Host,
    ssh: Arc<Ssh>,
    times: Times,
    out: Arc<Outbox>,
    asker: Arc<Asker>,
    files: Arc<Files>,
    stop: Stop,
    inner: Mutex<Inner>,
    tell: Box<dyn Fn(&State) + Send + Sync>,
}

/// Dropped, it ends, and so does what the other side does for it.
pub struct Connection(Arc<Link>);

impl fmt::Debug for Connection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Connection").field("host", &self.0.host).finish_non_exhaustive()
    }
}

/// News of a folder comes until this is dropped; then, one more at most.
pub struct Watching {
    link: Arc<Link>,
    channel: u64,
    _used: Use,
}

impl fmt::Debug for Watching {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Watching").field("channel", &self.channel).finish_non_exhaustive()
    }
}

impl Drop for Watching {
    fn drop(&mut self) {
        if lock(&self.link.inner).watched.remove(&self.channel).is_some() {
            self.link.say(self.channel, &Message::Unwatch);
        }
    }
}

impl Connection {
    /// Starts connecting to `host`, and tells `tell` of each new state, on another thread.
    pub(crate) fn start(
        host: &Host,
        ssh: &Arc<Ssh>,
        times: Times,
        tell: impl Fn(&State) + Send + Sync + 'static,
    ) -> Result<Self, Error> {
        let system = |why: std::io::Error| {
            Error::from_errno(why.raw_os_error().unwrap_or_default()).during("Can't connect")
        };
        let out = Arc::new(Outbox::new().map_err(system)?);
        let link = Arc::new(Link {
            host: host.clone(),
            ssh: Arc::clone(ssh),
            times,
            asker: Arc::new(Asker::of_window(Arc::clone(&out))),
            files: Arc::new(Files::new(Arc::clone(&out))),
            out,
            stop: Stop::new().map_err(system)?,
            inner: Mutex::new(Inner { state: State::Connecting, watched: HashMap::new() }),
            tell: Box::new(tell),
        });
        let running = Running(Arc::clone(&link));
        let thread = thread::Builder::new().name("connection".to_owned());
        thread.spawn(move || running.0.run()).map_err(system)?;
        Ok(Self(link))
    }

    #[must_use]
    pub fn host(&self) -> &Host {
        &self.0.host
    }

    #[must_use]
    pub fn state(&self) -> State {
        lock(&self.0.inner).state.clone()
    }

    /// Ends it, whoever still uses it.
    pub(crate) fn close(&self) {
        self.0.stop.set();
    }

    pub(crate) fn is_ready_to_use(&self) -> bool {
        self.0.asker.is_ready_to_use()
    }

    /// Watches a folder there. `tell` gets the news on another thread, but at once, on this one, if
    /// the connection has ended.
    pub fn watch(&self, folder: &Path, tell: impl Fn(News) + Send + Sync + 'static) -> Watching {
        let link = &self.0;
        let channel = link.asker.new_channel();
        let watching = Watching { link: Arc::clone(link), channel, _used: link.asker.begin_use() };
        let mut inner = lock(&link.inner);
        if let State::Ended(ended) = &inner.state {
            let ended = ended.clone();
            drop(inner);
            tell(News::Ended(ended));
            return watching;
        }
        let tell: Tell = Arc::new(tell);
        inner.watched.insert(channel, Arc::clone(&tell));
        drop(inner);
        if link.out.put(channel, &Message::Watch(folder.to_owned())).is_err() {
            let errno = Errno::NAMETOOLONG.raw_os_error();
            tell(News::Scan(Scan::Failed(u16::try_from(errno).unwrap_or_default())));
        }
        watching
    }

    /// What Properties shows of a file there. Blocks until it is known.
    ///
    /// # Errors
    /// What the other machine says, or why there is no connection.
    pub fn info(
        &self,
        path: &Path,
        is_cancelled: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Result<Info, Error> {
        self.0.asker.info(path, is_cancelled)
    }

    /// The files there, as the source of a copy to here. `is_move`: it may delete what it copied.
    #[must_use]
    pub fn open_session(&self, is_move: bool) -> Arc<Session> {
        self.0.asker.open_session(is_move)
    }

    /// The same for `paths` and what is in them alone, for passing it on to a third machine.
    ///
    /// # Errors
    /// When one of them is too long to be said.
    pub fn open_session_for(
        &self,
        is_move: bool,
        paths: &[PathBuf],
    ) -> Result<Arc<Session>, Error> {
        self.0.asker.open_session_for(is_move, paths)
    }

    /// Lets a job there read `paths` until what is returned is dropped: files of this machine, or of
    /// the one that `there` is a session with. `is_move`: it may delete what it copied.
    ///
    /// # Errors
    /// When one of them can't be sent.
    pub fn share(
        &self,
        paths: &[PathBuf],
        is_move: bool,
        there: Option<Arc<Session>>,
    ) -> Result<Shared, Error> {
        self.0.files.share(paths, is_move, there)
    }

    /// Has the other machine do `work` with `sources`. Blocks until it is done, or `hooks` say that
    /// it is cancelled and the other machine that it stopped.
    ///
    /// # Errors
    /// Those of the work, or why there is no connection.
    pub fn run(
        &self,
        work: Work,
        sources: &[PathBuf],
        hooks: &mut dyn fs::Hooks,
    ) -> (Made, Result<(), Error>) {
        self.0.asker.run(work, sources, hooks)
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.0.stop.set();
    }
}

/// Keeps the promise that a connection's end is told, however its thread ends.
struct Running(Arc<Link>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.end(&Error::new(Kind::Failed, "The connection ended").into());
    }
}

/// The last line that says something.
fn last_line(said: &[u8]) -> Option<String> {
    let text = to_shown(said);
    let line = text.lines().rev().map(str::trim).find(|line| !line.is_empty())?;
    Some(cut(line, SHOWN_MAX).to_owned())
}

fn needs_login(said: &[u8]) -> bool {
    let text = to_shown(said);
    LOGIN_SIGNS.iter().any(|sign| text.contains(sign))
}

fn closed() -> Error {
    Error::new(Kind::Closed, "Closed")
}

/// How the first words went.
enum Greeted {
    Met(Talk, Hello),
    /// This build isn't there.
    Missing,
}

impl Link {
    /// Says something that has neither name nor path, so it can be said.
    fn say(&self, channel: u64, message: &Message) {
        self.out.put(channel, message).unwrap_or_default();
    }

    fn is_watched(&self, channel: u64) -> bool {
        lock(&self.inner).watched.contains_key(&channel)
    }

    /// The whole life of a connection.
    fn run(&self) {
        let (mut talk, hello) = match self.connect() {
            Ok(met) => met,
            Err(ended) => return self.end(&ended),
        };
        let machine = peer::machine_id();
        let is_this_machine = !machine.is_empty() && machine == hello.machine;
        let state = State::Ready(Arc::new(Met { hello, is_this_machine }));
        lock(&self.inner).state = state.clone();
        (self.tell)(&state);
        let why = match self.converse(&mut talk) {
            Ok(()) => {
                let end = talk.end(GRACE);
                let host = self.host.as_str();
                let words = last_line(&end.said).map(|line| format!(": {line}"));
                let words = words.unwrap_or_default();
                Error::new(Kind::Closed, format!("The connection to {host} ended{words}"))
            }
            Err(why) => {
                // The window needn't wait for ssh.
                self.end(&why.into());
                drop(talk.end(GRACE));
                return;
            }
        };
        self.end(&why.into());
    }

    /// Tells everybody, the first time.
    fn end(&self, ended: &Ended) {
        let mut inner = lock(&self.inner);
        if matches!(inner.state, State::Ended(_)) {
            return;
        }
        let state = State::Ended(ended.clone());
        inner.state = state.clone();
        let watched = std::mem::take(&mut inner.watched);
        drop(inner);
        self.asker.end(ended.error.clone());
        self.files.end();
        self.out.close();
        for tell in watched.into_values() {
            tell(News::Ended(ended.clone()));
        }
        (self.tell)(&state);
    }

    /// Starts quoin-serve there, and sends it first if need be.
    fn connect(&self) -> Result<(Talk, Hello), Ended> {
        if let Greeted::Met(talk, hello) = self.greet()? {
            return Ok((talk, hello));
        }
        self.install()?;
        match self.greet()? {
            Greeted::Met(talk, hello) => Ok((talk, hello)),
            Greeted::Missing => {
                let host = self.host.as_str();
                let text = format!("Quoin on {host} didn't start after it was set up");
                Err(Error::new(Kind::Failed, text).into())
            }
        }
    }

    fn misunderstood(&self) -> Error {
        let text = format!("{} sent something Quoin doesn't understand", self.host.as_str());
        Error::new(Kind::InvalidData, text)
    }

    fn silent(&self) -> Error {
        Error::new(Kind::TimedOut, format!("{} didn't answer in time", self.host.as_str()))
    }

    /// Starts the server, and hears who it is.
    fn greet(&self) -> Result<Greeted, Ended> {
        let host = self.host.as_str();
        let mut talk = Talk::start(&self.ssh.quietly(&self.host, &self.ssh.start_there()))?;
        let started = Instant::now();
        let mut is_ours = false;
        loop {
            if !is_ours {
                match read_greeting(talk.input()) {
                    FromServer::Greeting(greeting, size) => {
                        if greeting.version != proto::VERSION || greeting.build != self.ssh.build {
                            return Ok(Greeted::Missing); // to be replaced
                        }
                        drop(talk.input().drain(..size));
                        is_ours = true;
                    }
                    FromServer::Incomplete => {}
                    FromServer::Other => {
                        let noise = to_shown(talk.input()).replace(['\r', '\n'], " ");
                        let noise = cut(&noise, NOISE_MAX).trim();
                        let text = format!(
                            "{host} printed “{noise}” before Quoin could start there. A shell \
                             startup file prints that even when not logging in interactively; it \
                             must stay quiet then."
                        );
                        return Err(Error::new(Kind::InvalidData, text).into());
                    }
                }
            }
            if is_ours {
                let frame = next_frame(talk.input()).map_err(|Malformed| self.misunderstood())?;
                if let Some(frame) = frame {
                    let size = frame.size;
                    let Ok(Message::Hello(hello)) = decode(&frame) else {
                        return Err(self.misunderstood().into());
                    };
                    drop(talk.input().drain(..size));
                    return Ok(Greeted::Met(talk, hello));
                }
            }
            if !talk.is_open() {
                let end = talk.end(GRACE);
                if end.status.is_some_and(|status| NOT_RUN.contains(&status)) {
                    return Ok(Greeted::Missing);
                }
                let why = last_line(&end.said);
                let why = why.as_deref().unwrap_or("ssh ended without a word");
                let text = format!("Couldn't connect to {host}: {why}");
                let needs_login = needs_login(&end.said);
                return Err(Ended { error: Error::new(Kind::Failed, text), needs_login });
            }
            if self.stop.is_set() {
                return Err(closed().into());
            }
            let left = self.times.connect.saturating_sub(started.elapsed());
            if left.is_zero() {
                return Err(Ended { error: self.silent(), needs_login: needs_login(talk.said()) });
            }
            talk.wait(&[self.stop.as_fd()], false, left)?;
        }
    }

    /// Sends quoin-serve there. May take long, but not without getting on.
    fn install(&self) -> Result<(), Ended> {
        let script = script(&self.ssh)?;
        let mut talk = Talk::start(&self.ssh.quietly(&self.host, "exec sh"))?;
        let mut left = script.as_slice();
        let mut got_on = Instant::now();
        while talk.is_open() {
            let time = self.times.connect.saturating_sub(got_on.elapsed());
            if self.stop.is_set() {
                return Err(closed().into());
            }
            if time.is_zero() {
                return Err(self.silent().into());
            }
            if talk.wait(&[self.stop.as_fd()], !left.is_empty(), time)? {
                got_on = Instant::now();
            }
            if talk.input().len() > INSTALL_SAYS_MAX {
                break;
            }
            // Of a shell that has ended, the rest says why.
            let sent = if left.is_empty() { 0 } else { talk.write(left).unwrap_or(left.len()) };
            if sent > 0 {
                got_on = Instant::now();
                left = left.get(sent..).unwrap_or_default();
                if left.is_empty() {
                    talk.finish_writing();
                }
            }
        }
        let says = std::mem::take(talk.input());
        let end = talk.end(GRACE);
        let is_done = says.windows(INSTALLED.len()).any(|part| part == INSTALLED);
        if end.status == Some(0) && is_done {
            return Ok(());
        }
        let why = last_line(&end.said).unwrap_or_else(|| "the install step failed".to_owned());
        let text = format!("Couldn't set up Quoin on {}: {why}", self.host.as_str());
        Err(Error::new(Kind::Failed, text).into())
    }

    /// Passes on what comes and what goes. `Ok`: the other side has ended it.
    fn converse(&self, talk: &mut Talk) -> Result<(), Error> {
        let failed = |why: std::io::Error| {
            Error::from_errno(why.raw_os_error().unwrap_or_default()).during("The connection ended")
        };
        let ticks = Ticks::every(self.times.ping).map_err(failed)?;
        let slept_before = (self.times.asleep)();
        let mut heard = Instant::now();
        let mut incoming = Incoming { link: self, git: HashMap::new() };
        loop {
            incoming.handle_all(talk.input()).map_err(|Malformed| self.misunderstood())?;
            if !talk.is_open() {
                return Ok(());
            }
            if self.stop.is_set() {
                return Err(closed());
            }
            let left = self.times.silence.saturating_sub(heard.elapsed());
            if left.is_zero() {
                let (host, seconds) = (self.host.as_str(), self.times.silence.as_secs());
                let text = format!("No answer from {host} for {seconds} seconds");
                return Err(Error::new(Kind::TimedOut, text));
            }
            let others = [self.stop.as_fd(), self.out.as_fd(), ticks.as_fd()];
            if talk.wait(&others, !self.out.is_empty(), left)? {
                heard = Instant::now();
            }
            if ticks.take() {
                self.look_after(slept_before)?;
            }
            if self.out.is_flooded() {
                return Err(self.misunderstood());
            }
            let mut sent = 0;
            let written = self.out.send(|bytes| {
                sent = talk.write(bytes)?;
                Ok(sent)
            });
            if written.is_err() {
                return Ok(());
            }
            // While much is on its way, over a slow line, it can't have heard our question whether it is
            // still there. A line that is dead soon takes no more.
            if sent > 0 && !self.out.is_empty() {
                heard = Instant::now();
            }
        }
    }

    /// What has to be done every now and then.
    fn look_after(&self, slept_before: Duration) -> Result<(), Error> {
        let slept = (self.times.asleep)().saturating_sub(slept_before);
        if slept >= self.times.ping {
            // With what else was silent, too long for the other side.
            return Err(Error::new(Kind::Closed, "This computer was asleep"));
        }
        let unused = || Error::new(Kind::Closed, "Closed, as nothing was using it");
        if self.asker.end_if_unused(self.times.unused, unused) {
            return Err(unused());
        }
        self.say(0, &Message::Ping);
        Ok(())
    }
}

/// What the other side says, on its way to whom it is for.
struct Incoming<'a> {
    link: &'a Link,
    /// What git says of a folder there, until all parts of it have come.
    git: HashMap<u64, GitFolder>,
}

impl Incoming<'_> {
    /// Handles all that is complete in `input`, and takes it out.
    fn handle_all(&mut self, input: &mut Vec<u8>) -> Result<(), Malformed> {
        let mut used = 0_usize;
        while let Some(frame) = next_frame(input.get(used..).unwrap_or_default())? {
            self.handle(frame.channel, decode(&frame)?)?;
            used = used.saturating_add(frame.size);
        }
        drop(input.drain(..used));
        Ok(())
    }

    fn tell(&self, channel: u64, news: News) -> Result<(), Malformed> {
        if channel == 0 {
            return Err(Malformed);
        }
        // Not under the lock: who is told may stop watching.
        let tell = lock(&self.link.inner).watched.get(&channel).cloned();
        // It may just have stopped.
        if let Some(tell) = tell {
            tell(news);
        }
        Ok(())
    }

    /// `more`: the names go on in the next part.
    fn git(&mut self, channel: u64, part: Option<GitFolder>, more: bool) -> Result<(), Malformed> {
        let folder = match (self.git.remove(&channel), part) {
            (None, part) => part,
            (Some(_), None) => return Err(Malformed),
            (Some(mut folder), Some(part)) => {
                folder.names.extend(part.names);
                Some(folder)
            }
        };
        if !more {
            return self.tell(channel, News::Git(folder));
        }
        let is_watched = self.link.is_watched(channel);
        match folder {
            Some(folder) if folder.names.len() <= GIT_NAMES_MAX => {
                if is_watched {
                    self.git.insert(channel, folder);
                }
                Ok(())
            }
            Some(_) | None => Err(Malformed),
        }
    }

    fn handle(&mut self, channel: u64, message: Message) -> Result<(), Malformed> {
        let link = self.link;
        let Some(message) = link.asker.take(channel, message)? else { return Ok(()) };
        match message {
            Message::Scan(scan) => self.tell(channel, News::Scan(scan))?,
            Message::Git { folder, more } => self.git(channel, folder, more)?,
            // For the server's jobs.
            Message::List { session, path } => link.files.list(channel, session, &path),
            Message::Lstat { session, path } => link.files.details(channel, session, &path),
            Message::Read { session, path, credit } => {
                link.files.read(channel, session, &path, credit)?;
            }
            Message::Credit(bytes) => link.files.allow(channel, bytes),
            Message::Cancel => link.files.cancel(channel),
            Message::Remove { session, path } => link.files.remove(channel, session, &path),
            // What it had to say of a watched folder couldn't be said.
            Message::Failed(_) if self.link.is_watched(channel) => {
                let errno = u16::try_from(Errno::NAMETOOLONG.raw_os_error()).unwrap_or_default();
                self.tell(channel, News::Scan(Scan::Failed(errno)))?;
            }
            // It was heard, which is all it is for.
            Message::Pong
            // Answers to what nobody waits for any more.
            | Message::Info(_)
            | Message::Resolved(_)
            | Message::Question(_)
            | Message::Progress { .. }
            | Message::Created(_)
            | Message::Uploaded(_)
            | Message::Done
            | Message::Failed(_)
            | Message::Listing { .. }
            | Message::Stated(_)
            | Message::Data(_)
            | Message::End { .. }
            | Message::Removed => {}
            // What a server may not say, or not now.
            Message::Hello(_)
            | Message::Watch(_)
            | Message::Unwatch
            | Message::GetInfo(_)
            | Message::Resolve(_)
            | Message::Ping
            | Message::Session { .. }
            | Message::Forget
            | Message::Sources(_)
            | Message::Job(_)
            | Message::Answer { .. } => return Err(Malformed),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::needs_login;

    #[test]
    fn only_what_a_person_can_settle_asks_for_a_login() {
        for said in [
            "me@ws: Permission denied (publickey).\r\n",
            "Host key verification failed.\r\n",
            "No ED25519 host key is known for ws and you have requested strict checking.\r\n",
        ] {
            assert!(needs_login(said.as_bytes()), "{said}");
        }
        for said in [
            "",
            "ssh: connect to host ws port 22: Connection refused\r\n",
            "ssh: Could not resolve hostname ws: Name or service not known\r\n",
        ] {
            assert!(!needs_login(said.as_bytes()), "{said}");
        }
    }
}
