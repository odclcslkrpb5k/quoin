//! Serving one window. This thread only reads and writes, and never waits for one of the two alone, so
//! a slow window can't stop it, and it can't keep a window waiting. Everything that touches a disk is
//! done by others: `watch` for the folders, `peer` for the rest.
//!
//! The window says something every few seconds. When it doesn't, it is gone without a goodbye (its
//! machine sleeps, or has another network now, which TCP may not notice for hours), and this ends,
//! rather than hold on to what it watches.

use std::collections::HashMap;
use std::io;
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use base::{Error, Kind, Scan};
use fs::{Home, Settings};
use peer::{Asker, Files, Jobs, Outbox};
use proto::{Hello, Malformed, Message, decode, greeting, next_frame};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::OFlags;
use rustix::io::Errno;
use watch::git::{Git, GitWatch, watch_git};
use watch::{FolderWatch, watch_folder};

use crate::say;

/// How much is read at a time.
const CHUNK: usize = 64 << 10;
/// How long nothing may be heard from the window. `GBK_SERVE_IDLE_MS` shortens it, for tests.
const IDLE_MAX: Duration = Duration::from_secs(30);
/// And to no less than this.
const IDLE_MIN: Duration = Duration::from_millis(100);
/// How long jobs may take, in the end, to delete their temporary files.
const JOBS_PATIENCE: Duration = Duration::from_secs(2);
/// The longest machine id that is passed on; they have 32 characters.
const MACHINE_MAX: usize = 64;

/// Why it ended.
enum End {
    Closed,
    Broken(io::Error),
    Misunderstood,
    Idle,
}

impl From<Malformed> for End {
    fn from(_: Malformed) -> Self {
        Self::Misunderstood
    }
}

/// A folder that the window shows. Dropped, it says nothing more.
struct Watched {
    /// Also set once there is nothing more to come.
    is_over: Arc<AtomicBool>,
    /// Dropped with it, and thereby stopped.
    _watches: (FolderWatch, Option<GitWatch>),
}

impl Drop for Watched {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::Release);
    }
}

struct Server {
    out: Arc<Outbox>,
    watched: HashMap<u64, Watched>,
    files: Arc<Files>,
    asker: Arc<Asker>,
    jobs: Arc<Jobs>,
}

/// What the machine calls itself, if it does.
fn machine_id() -> String {
    let id = std::fs::read_to_string("/etc/machine-id").unwrap_or_default();
    let id = id.trim();
    let is_one = id.len() <= MACHINE_MAX && id.bytes().all(|byte| byte.is_ascii_hexdigit());
    if is_one { id.to_owned() } else { String::new() }
}

fn idle_limit() -> Duration {
    let set = std::env::var("GBK_SERVE_IDLE_MS").ok().and_then(|ms| ms.parse().ok());
    let set = set.map(Duration::from_millis);
    set.filter(|set| (IDLE_MIN..=IDLE_MAX).contains(set)).unwrap_or(IDLE_MAX)
}

impl Server {
    fn new(out: &Arc<Outbox>, home: Home) -> Self {
        let asker = Arc::new(Asker::of_server(Arc::clone(out)));
        let settings = Settings { home, ..Settings::default() };
        Self {
            out: Arc::clone(out),
            watched: HashMap::new(),
            files: Arc::new(Files::new(Arc::clone(out))),
            jobs: Arc::new(Jobs::new(Arc::clone(&asker), Arc::clone(out), settings)),
            asker,
        }
    }

    /// Watches a folder and what git says of it, both on this channel.
    fn watch(&mut self, channel: u64, folder: &Path) -> Result<(), Malformed> {
        let is_in_use = |watched: &Watched| !watched.is_over.load(Ordering::Acquire);
        if channel == 0 || self.watched.get(&channel).is_some_and(is_in_use) {
            return Err(Malformed);
        }
        let is_over = Arc::new(AtomicBool::new(false));
        let teller = || {
            let (out, is_over) = (Arc::clone(&self.out), Arc::clone(&is_over));
            move |message: &Message| {
                out.answer_in_turn(channel, message, || !is_over.load(Ordering::Acquire));
            }
        };
        let tell = teller();
        let git = watch_git(folder, Git::default(), move |folder| {
            tell(&Message::Git { folder, more: false });
        });
        // Without a thread for it, the folder is shown without git.
        let git = git.ok();
        let (tell, ends, poker) =
            (teller(), Arc::clone(&is_over), git.as_ref().map(GitWatch::poker));
        let watch = watch_folder(folder, move |scan| {
            let is_change = matches!(scan, Scan::Change { .. });
            let is_last = matches!(scan, Scan::Failed(_) | Scan::Gone);
            tell(&Message::Scan(scan));
            // What changes there may change what git says of it.
            if let Some(poker) = poker.as_ref().filter(|_| is_change) {
                poker.poke();
            }
            if is_last {
                ends.store(true, Ordering::Release);
            }
        });
        match watch {
            Ok(folder) => {
                let watched = Watched { is_over, _watches: (folder, git) };
                self.watched.insert(channel, watched);
            }
            Err(why) => {
                let errno = why.raw_os_error().and_then(|errno| u16::try_from(errno).ok());
                let failed = Scan::Failed(errno.unwrap_or_default());
                self.out.answer(channel, &Message::Scan(failed));
            }
        }
        Ok(())
    }

    /// What came on a channel.
    fn handle(&mut self, channel: u64, message: Message) -> Result<(), Malformed> {
        let Some(message) = self.asker.take(channel, message)? else { return Ok(()) };
        match message {
            Message::Watch(folder) => self.watch(channel, &folder)?,
            Message::Unwatch => drop(self.watched.remove(&channel)),
            Message::Ping => self.out.answer(channel, &Message::Pong),
            Message::GetInfo(path) => self.files.info(channel, path),
            Message::Resolve(path) => self.files.resolve(channel, path),
            Message::Session { keeps_record } => self.files.open_session(channel, keeps_record)?,
            Message::Forget => self.files.close_session(channel),
            Message::List { session, path } => self.files.list(channel, session, path),
            Message::Lstat { session, path } => self.files.details(channel, session, path),
            Message::Read { session, path, credit } => {
                self.files.read(channel, session, path, credit)?;
            }
            Message::Credit(bytes) => self.files.allow(channel, bytes),
            Message::Remove { session, path } => self.files.remove(channel, session, path),
            Message::Sources(sources) => self.jobs.add_sources(channel, sources)?,
            Message::Job(work) => self.jobs.start(channel, work)?,
            Message::Answer { choice, for_all } => self.jobs.answer(channel, choice, for_all),
            Message::Cancel => {
                // Of a read or a job, whichever this channel has.
                self.files.cancel(channel);
                self.jobs.cancel(channel);
            }
            // Answers to a job that has ended meanwhile.
            Message::Listing { .. }
            | Message::Stated(_)
            | Message::Data(_)
            | Message::End { .. }
            | Message::Removed
            | Message::Failed(_) => {}
            // What only the server says.
            Message::Hello(_)
            | Message::Scan(_)
            | Message::Git { .. }
            | Message::Info(_)
            | Message::Resolved(_)
            | Message::Pong
            | Message::Question(_)
            | Message::Progress { .. }
            | Message::Created(_)
            | Message::Uploaded(_)
            | Message::Done => return Err(Malformed),
        }
        Ok(())
    }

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

    fn run(&mut self, idle_limit: Duration) -> End {
        let (from, to) = (io::stdin(), io::stdout());
        let mut input = Vec::new();
        let mut heard = Instant::now();
        loop {
            let left = idle_limit.saturating_sub(heard.elapsed());
            if left.is_zero() {
                return End::Idle;
            }
            let writing = if self.out.is_empty() { PollFlags::empty() } else { PollFlags::OUT };
            let mut fds = [
                PollFd::new(&from, PollFlags::IN),
                PollFd::new(&to, writing),
                PollFd::new(&*self.out, PollFlags::IN),
            ];
            match poll(&mut fds, Timespec::try_from(left).ok().as_ref()) {
                Err(Errno::INTR) => continue,
                Err(errno) => return End::Broken(errno.into()),
                Ok(_) => {}
            }
            let [reading, writing, _] = fds.map(|fd| fd.revents());
            if !reading.is_empty() {
                input.reserve(CHUNK);
                match rustix::io::read(&from, rustix::buffer::spare_capacity(&mut input)) {
                    Err(Errno::AGAIN | Errno::INTR) => {}
                    Ok(0) | Err(_) => return End::Closed,
                    Ok(_) => {
                        heard = Instant::now();
                        if let Err(why) = self.handle_all(&mut input) {
                            return why.into();
                        }
                    }
                }
            }
            if writing.intersects(PollFlags::ERR | PollFlags::HUP) {
                return End::Closed;
            }
            let sent = self.out.send(|bytes| match rustix::io::write(&to, bytes) {
                Err(Errno::AGAIN | Errno::INTR) => Ok(0),
                written => Ok(written?),
            });
            if sent.is_err() {
                return End::Closed;
            }
        }
    }

    /// Jobs stop and delete their temporary files. What only reads ends by itself, or with the process.
    fn end(mut self) {
        self.asker.end(Error::new(Kind::Closed, "The other machine went away"));
        self.out.close();
        self.watched.clear();
        self.files.end();
        self.jobs.end(JOBS_PATIENCE);
    }
}

fn set_up(build: &str) -> io::Result<Server> {
    for end in [io::stdin().as_fd(), io::stdout().as_fd()] {
        let flags = rustix::fs::fcntl_getfl(end)?;
        rustix::fs::fcntl_setfl(end, flags | OFlags::NONBLOCK)?;
    }
    let out = Arc::new(Outbox::new()?);
    let home = Home::from_env();
    let folder = if home.folder.is_absolute() { home.folder.clone() } else { PathBuf::from("/") };
    out.put_bytes(&greeting(build));
    let hello = Hello {
        version: proto::VERSION,
        build: build.to_owned(),
        machine: machine_id(),
        uid: rustix::process::getuid().as_raw(),
        home: folder,
    };
    out.answer(0, &Message::Hello(hello));
    Ok(Server::new(&out, home))
}

/// Serves on standard input and output, until the window is done.
pub(crate) fn serve(build: &str) -> ExitCode {
    let mut server = match set_up(build) {
        Ok(server) => server,
        Err(why) => {
            say(&format!("can't start: {why}"));
            return ExitCode::FAILURE;
        }
    };
    let end = server.run(idle_limit());
    let status = match end {
        End::Closed => 0,
        End::Broken(why) => {
            say(&format!("can't wait for its input: {why}"));
            1
        }
        End::Misunderstood => {
            say("the other end said something that Quoin wouldn't");
            3
        }
        End::Idle => {
            say("nothing from the other end for a while; stopping");
            4
        }
    };
    server.end();
    ExitCode::from(status)
}
