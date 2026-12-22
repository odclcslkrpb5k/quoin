//! What is in a folder, here or on another machine, as long as somebody looks at it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use base::{Error, GitFolder, Scan};
use logic::{Host, Place};
use watch::git::{Git, GitWatch, watch_git};
use watch::{FolderWatch, watch_folder};

use crate::connection::{Ended, News};
use crate::machines::Machines;
use crate::system;

/// How long to wait after a connection was lost, before the next try. Twice as long each time.
const RETRY: Duration = Duration::from_secs(1);
const RETRY_MAX: Duration = Duration::from_secs(30);

/// News of a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderNews {
    Scan(Scan),
    /// What git says of it; `None` outside of a work tree.
    Git(Option<GitFolder>),
    /// There is no connection to its machine. It is tried again, and then there is a new listing.
    Lost(Ended),
}

type Tell = Arc<dyn Fn(FolderNews) + Send + Sync>;

enum Order {
    /// All of it has been listed: the connection works.
    Listed,
    Lost(Ended),
    Retry,
    Stop,
}

#[derive(Debug)]
enum Eyes {
    Here { _folder: FolderWatch, git: Option<GitWatch> },
    There(Sender<Order>),
}

/// News comes until this is dropped; then, one more at most.
#[derive(Debug)]
pub struct LiveFolder(Eyes);

impl LiveFolder {
    /// Tells what is in `place` and what changes there, on other threads.
    ///
    /// # Errors
    /// When there are too many threads or open files.
    pub fn open(
        machines: &Arc<Machines>,
        place: &Place,
        tell: impl Fn(FolderNews) + Send + Sync + 'static,
    ) -> Result<Self, Error> {
        let tell: Tell = Arc::new(tell);
        if let Some(path) = place.as_local() {
            return watch_here(path, &tell).map(Self);
        }
        let host = place.host().cloned().ok_or_else(Error::cancelled)?; // it is one or the other
        let path = crate::job::path_there(place);
        let (orders, inbox) = channel();
        let far = Far { machines: Arc::clone(machines), host, path, tell, orders: orders.clone() };
        let thread = thread::Builder::new().name("far folder".to_owned());
        thread.spawn(move || far.follow(&inbox)).map_err(|why| system(&why))?;
        Ok(Self(Eyes::There(orders)))
    }

    /// Without a connection, tries again now, and not only after a while.
    pub fn retry(&self) {
        if let Eyes::There(orders) = &self.0 {
            // Its thread ends only with this.
            drop(orders.send(Order::Retry));
        }
    }

    /// Asks git again, as when the window is used again: git's own files may have changed unseen.
    pub fn ask_git(&self) {
        if let Eyes::Here { git: Some(git), .. } = &self.0 {
            git.poker().poke();
        }
    }
}

impl Drop for LiveFolder {
    fn drop(&mut self) {
        if let Eyes::There(orders) = &self.0 {
            drop(orders.send(Order::Stop));
        }
    }
}

fn watch_here(path: &Path, tell: &Tell) -> Result<Eyes, Error> {
    let git_tell = Arc::clone(tell);
    // Without git there is a folder all the same.
    let git = watch_git(path, Git::default(), move |git| git_tell(FolderNews::Git(git))).ok();
    let poker = git.as_ref().map(GitWatch::poker);
    let tell = Arc::clone(tell);
    let folder = watch_folder(path, move |scan| {
        let is_change = matches!(scan, Scan::Change { .. });
        tell(FolderNews::Scan(scan));
        if let Some(poker) = poker.as_ref().filter(|_| is_change) {
            poker.poke();
        }
    });
    Ok(Eyes::Here { _folder: folder.map_err(|why| system(&why))?, git })
}

/// A folder of another machine.
struct Far {
    machines: Arc<Machines>,
    host: Host,
    path: PathBuf,
    tell: Tell,
    /// To itself, from the connection's thread.
    orders: Sender<Order>,
}

impl Far {
    /// Until nobody looks any more. The connection is kept meanwhile.
    fn follow(&self, inbox: &Receiver<Order>) {
        let mut wait = RETRY;
        loop {
            let Some(ended) = self.watch(inbox, &mut wait) else { return };
            (self.tell)(FolderNews::Lost(ended));
            let started = Instant::now();
            loop {
                match inbox.recv_timeout(wait.saturating_sub(started.elapsed())) {
                    Err(RecvTimeoutError::Timeout) => {
                        wait = wait.saturating_mul(2).min(RETRY_MAX);
                        break;
                    }
                    Ok(Order::Retry) => {
                        wait = RETRY;
                        break;
                    }
                    Ok(Order::Listed | Order::Lost(_)) => {} // of a connection that is gone
                    Ok(Order::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        }
    }

    /// Watches it over one connection. Gives why that ended, or none if this is to stop.
    fn watch(&self, inbox: &Receiver<Order>, wait: &mut Duration) -> Option<Ended> {
        let connection = match self.machines.connect(&self.host) {
            Ok(connection) => connection,
            Err(why) => return Some(why.into()),
        };
        let (tell, orders) = (Arc::clone(&self.tell), self.orders.clone());
        // Nobody reads the orders only when nobody looks any more.
        let order = move |order| drop(orders.send(order));
        let _watching = connection.watch(&self.path, move |news| match news {
            News::Scan(scan) => {
                if matches!(scan, Scan::Chunk { is_last: true, .. }) {
                    order(Order::Listed);
                }
                tell(FolderNews::Scan(scan));
            }
            News::Git(git) => tell(FolderNews::Git(git)),
            News::Ended(ended) => order(Order::Lost(ended)),
        });
        loop {
            match inbox.recv() {
                Ok(Order::Listed) => *wait = RETRY,
                Ok(Order::Lost(ended)) => return Some(ended),
                Ok(Order::Retry) => {}
                Ok(Order::Stop) | Err(_) => return None,
            }
        }
    }
}
