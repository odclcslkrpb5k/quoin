//! Following a folder's status. Git is asked again when something changed in its own files (a commit,
//! something staged), and when whoever watches the folder says that something changed there: not at
//! once, but when things have been quiet for a moment, and never for more than half of the time.

use std::io;
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use base::{Error, GitFolder, Kind};
use rustix::fs::inotify::WatchFlags;

use super::place::{Place, clean, find};
use super::run::{Git, STATUS_TIME};
use super::status::Status;
use crate::hub::Watcher;
use crate::wake::wait;
use crate::{Stop, Wake};

/// Git is asked when nothing has changed for so long...
const QUIET: Duration = Duration::from_millis(200);
/// ...or when a change has waited this long.
const DELAY_MAX: Duration = Duration::from_secs(1);
/// Events that may wait. Only whether there are any counts.
const EVENTS_MAX: usize = 1024;

#[derive(Debug)]
struct Signals {
    stop: Stop,
    poke: Wake,
}

/// A watch on what git says of a folder. Dropped: it stops soon, and git with it.
#[derive(Debug)]
pub struct GitWatch(Arc<Signals>);

/// Tells a [`GitWatch`] that something changed in the folder.
#[derive(Clone, Debug)]
pub struct Poker(Arc<Signals>);

impl Poker {
    pub fn poke(&self) {
        self.0.poke.wake();
    }
}

impl GitWatch {
    #[must_use]
    pub fn poker(&self) -> Poker {
        Poker(Arc::clone(&self.0))
    }
}

impl Drop for GitWatch {
    fn drop(&mut self) {
        self.0.stop.set();
    }
}

/// Tells what `git` says of `folder` now, and whenever that may have changed, until the watch is
/// dropped. `None`, once, while it isn't in a work tree.
///
/// # Errors
/// When there are too many threads or open files.
pub fn watch_git(
    folder: &Path,
    git: Git,
    tell: impl FnMut(Option<GitFolder>) + Send + 'static,
) -> io::Result<GitWatch> {
    let signals = Arc::new(Signals { stop: Stop::new()?, poke: Wake::new()? });
    let watch = GitWatch(Arc::clone(&signals));
    let mut follower = Follower { folder: clean(Path::new("/"), folder), git, signals, tell };
    thread::Builder::new().name("git".to_owned()).spawn(move || follower.work())?;
    Ok(watch)
}

/// Changes that git hasn't been asked about yet.
#[derive(Clone, Copy, Debug)]
struct Waiting {
    first: Instant,
    last: Instant,
}

impl Waiting {
    /// When to ask.
    fn due(self, not_before: Instant) -> Instant {
        let quiet = self.last.checked_add(QUIET).unwrap_or(self.last);
        let latest = self.first.checked_add(DELAY_MAX).unwrap_or(self.first);
        quiet.min(latest).max(not_before)
    }
}

/// Eyes on git's own files. Without them the status still follows the folder's changes.
fn eyes_on(git_folder: &Path) -> Option<Watcher> {
    let what = WatchFlags::CLOSE_WRITE | WatchFlags::MOVED_TO | WatchFlags::DELETE;
    let mut watcher = Watcher::new(EVENTS_MAX).ok()?;
    // The second one is there only after the first commit.
    let own = watcher.add(git_folder, what).is_ok();
    let logs = watcher.add(&git_folder.join("logs"), what | WatchFlags::MODIFY).is_ok();
    (own || logs).then_some(watcher)
}

/// Did anything but git's locks change, which come and go around each write?
fn has_changed(eyes: &Watcher) -> bool {
    let news = eyes.take();
    news.is_incomplete
        || news.events.iter().any(|event| {
            let name = event.name.as_ref().map(|name| name.as_encoded_bytes());
            !name.is_some_and(|name| name.ends_with(b".lock"))
        })
}

struct Follower<T> {
    folder: PathBuf,
    git: Git,
    signals: Arc<Signals>,
    tell: T,
}

impl<T: FnMut(Option<GitFolder>)> Follower<T> {
    /// `None` without git: nothing to show, rather than the same complaint in every folder.
    fn look(&self, top: &Path) -> Option<GitFolder> {
        let read = || -> Result<GitFolder, Error> {
            let whole = "".as_ref();
            let stop: &dyn AsFd = &self.signals.stop;
            let output = self.git.status(top, whole, STATUS_TIME, Some(stop))?;
            let status = Status::read(&output)?;
            let folder = self.folder.strip_prefix(top).unwrap_or(Path::new(""));
            let (names, others) = status.in_folder(folder.as_os_str());
            let summary = Some(status.summary());
            let upstream = status.upstream().map(str::to_owned);
            Ok(GitFolder { error: None, summary, upstream, names, others })
        };
        match read() {
            Ok(folder) => Some(folder),
            Err(why) if why.kind == Kind::NotFound => None,
            Err(why) => Some(GitFolder { error: Some(why.text), ..GitFolder::default() }),
        }
    }

    fn work(&mut self) {
        let signals = Arc::clone(&self.signals);
        let mut tree: Option<(Place, Option<Watcher>)> = None;
        let mut has_told_none = false;
        let mut not_before = Instant::now(); // at once, the first time
        let mut waiting = None;
        let mut is_first = true;
        while !signals.stop.is_set() {
            let due = waiting.map(|waiting: Waiting| waiting.due(not_before));
            if is_first || due.is_some_and(|due| Instant::now() >= due) {
                (is_first, waiting) = (false, None);
                tree = tree.or_else(|| {
                    let place = find(&self.folder)?;
                    let eyes = eyes_on(&place.git_folder);
                    Some((place, eyes))
                });
                let started = Instant::now();
                let found = tree.as_ref().and_then(|(place, _)| self.look(&place.top));
                let ended = Instant::now();
                not_before =
                    ended.checked_add(ended.saturating_duration_since(started)).unwrap_or(ended);
                if signals.stop.is_set() {
                    return;
                }
                if tree.is_some() || !has_told_none {
                    has_told_none = tree.is_none();
                    (self.tell)(found);
                }
                continue;
            }
            let eyes = tree.as_ref().and_then(|(_, eyes)| eyes.as_ref());
            let mut fds = vec![signals.stop.as_fd(), signals.poke.as_fd()];
            fds.extend(eyes.map(AsFd::as_fd));
            wait(&fds, due);
            let is_poked = signals.poke.take();
            if eyes.is_some_and(has_changed) || is_poked {
                let now = Instant::now();
                let first = waiting.map_or(now, |waiting| waiting.first);
                waiting = Some(Waiting { first, last: now });
            }
        }
    }
}
