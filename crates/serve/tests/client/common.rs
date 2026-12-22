//! Another machine, for tests: a home folder of its own, reached by a stand-in for ssh.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base::{Choice, Error, Kind, lock};
use client::{Done, Job, Machines, Report, Ssh, Task, Times, Tools};
use fs::{Home, Settings};
use logic::{Host, Place};
use proto::Question;

/// The build that the quoin-serve of this test says it is.
pub(crate) const BUILD: &str = match option_env!("GBK_VERSION") {
    Some(build) => build,
    None => "unset",
};
/// Longer than anything here takes.
pub(crate) const PATIENCE: Duration = Duration::from_secs(20);

/// Another machine: a home folder of its own on this one.
pub(crate) struct Machine {
    pub(crate) home: PathBuf,
}

/// So that tests in one process don't share a folder.
static MACHINES: AtomicU32 = AtomicU32::new(0);

impl Machine {
    pub(crate) fn new() -> Self {
        let number = MACHINES.fetch_add(1, Ordering::Relaxed);
        let name = format!("quoin-client-{}-{number}", std::process::id());
        let home = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&home).expect("a folder");
        Self { home }
    }

    pub(crate) fn ssh(&self) -> Ssh {
        let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fake-ssh");
        let set = |name: &str, value: PathBuf| {
            let mut word = OsString::from(name);
            word.push("=");
            word.push(value);
            word
        };
        let command = vec![
            OsString::from("env"),
            set("HOME", self.home.clone()),
            set("FAKE_SSH_LOG", self.home.join("log")),
            set("FAKE_SSH_PIDFILE", self.home.join("pid")),
            set("FAKE_SSH_MODE", self.home.join("mode")),
            fake.into_os_string(),
        ];
        let serve = Some(PathBuf::from(env!("CARGO_BIN_EXE_quoin-serve")));
        Ssh { command, serve, build: BUILD.to_owned() }
    }

    pub(crate) fn machines(&self, times: Times) -> Machines {
        Machines::new(self.ssh(), times, |_, _| ())
    }

    pub(crate) fn at(&self, path: impl AsRef<Path>) -> PathBuf {
        self.home.join(path)
    }

    pub(crate) fn put(&self, path: &str, text: impl AsRef<[u8]>) -> PathBuf {
        let path = self.at(path);
        std::fs::create_dir_all(path.parent().expect("in a folder")).expect("a folder");
        std::fs::write(&path, text).expect("a file");
        path
    }

    pub(crate) fn folder(&self, path: &str) -> PathBuf {
        let path = self.at(path);
        std::fs::create_dir_all(&path).expect("a folder");
        path
    }

    pub(crate) fn has(&self, path: &str) -> bool {
        self.at(path).symlink_metadata().is_ok()
    }

    pub(crate) fn text(&self, path: &str) -> String {
        std::fs::read_to_string(self.at(path)).expect("a file")
    }

    /// How often ssh was run.
    pub(crate) fn runs(&self) -> usize {
        std::fs::read_to_string(self.at("log")).unwrap_or_default().lines().count()
    }

    pub(crate) fn installed(&self) -> PathBuf {
        self.at(format!(".cache/quoin/serve/{BUILD}/quoin-serve"))
    }

    pub(crate) fn signal(&self, signal: &str) {
        let pid = self.text("pid");
        let sent = std::process::Command::new("kill").args([signal, pid.trim()]).status();
        assert!(sent.expect("kill runs").success(), "nobody to signal");
    }

    pub(crate) fn is_serving(&self) -> bool {
        Path::new("/proc").join(self.text("pid").trim()).join("exe").read_link().is_ok()
    }

    /// Unfinished files in a folder.
    pub(crate) fn has_leftovers(&self, folder: &str) -> bool {
        let entries = std::fs::read_dir(self.at(folder)).expect("a folder");
        entries.flatten().any(|entry| entry.file_name().to_string_lossy().starts_with(".gbk-tmp-"))
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.home));
    }
}

pub(crate) fn wait_until(what: &str, mut is_so: impl FnMut() -> bool) {
    let started = Instant::now();
    while !is_so() {
        assert!(started.elapsed() < PATIENCE, "it never came: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

pub(crate) fn host(name: &str) -> Host {
    Host::new(name).expect("a host")
}

/// Both machines: the folder "here" is this one's, "there" that of the one called "ws".
pub(crate) struct Desk {
    pub(crate) machine: Machine,
    pub(crate) tools: Tools,
}

impl Desk {
    pub(crate) fn new() -> Self {
        let machine = Machine::new();
        let home = Home { folder: machine.at("home"), data: machine.at("home/data") };
        let settings = Settings { home, ..Settings::default() };
        let machines = Arc::new(machine.machines(Times::default()));
        let tools = Tools { machines, settings, cache: machine.at("cache") };
        Self { machine, tools }
    }

    pub(crate) fn here(&self, path: &str) -> Place {
        Place::here(&self.machine.at(path)).expect("a place")
    }

    pub(crate) fn there(&self, path: &str) -> Place {
        Place::there(&host("ws"), &self.machine.at(path)).expect("a place")
    }

    pub(crate) fn start(&self, task: Task) -> (Job, Receiver<Report>) {
        let (tell, reports) = channel();
        let tell = Mutex::new(tell);
        // Nobody may listen any more.
        let job = Job::start(&self.tools, task, move |report| drop(lock(&tell).send(report)));
        (job, reports)
    }

    /// Does it, with the same answer to every question. What it asked comes too.
    pub(crate) fn work(
        &self,
        task: Task,
        choice: Choice,
    ) -> (Done, Result<(), Error>, Vec<Question>) {
        let (job, reports) = self.start(task);
        let mut questions = Vec::new();
        loop {
            match reports.recv_timeout(PATIENCE).expect("a report") {
                Report::Progress { .. } => {}
                Report::Question(question) => {
                    questions.push(question);
                    job.answer(choice, false);
                }
                Report::Finished(done, result) => return (done, result, questions),
            }
        }
    }

    /// The same, where nothing is asked and nothing fails.
    pub(crate) fn quietly(&self, task: Task) -> Done {
        let (done, result, questions) = self.work(task, Choice::Cancel);
        assert_eq!((result, questions), (Ok(()), vec![]));
        done
    }

    pub(crate) fn kind_of_failure(&self, task: Task) -> Option<Kind> {
        let (_, result, questions) = self.work(task, Choice::Cancel);
        assert_eq!(questions, []);
        result.err().map(|why| why.kind)
    }

    /// Files that a job left while they weren't ready.
    pub(crate) fn staged(&self) -> usize {
        std::fs::read_dir(self.machine.at("cache/quoin/paste")).map_or(0, Iterator::count)
    }
}
