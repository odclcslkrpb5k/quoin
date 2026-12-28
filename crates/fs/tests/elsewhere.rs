//! What is asked about another machine's files never happens to this one's; and what is told of files.

#![expect(clippy::expect_used, clippy::panic, reason = "a test's own helpers may fail the test")]

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use base::{Choice, Details, Error, Kind};
use fs::{Answer, Hooks, Item, Job, Local, Settings, Source, SourceFile};

/// Another machine that happens to have the same files.
struct Elsewhere;

impl Source for Elsewhere {
    fn is_local(&self) -> bool {
        false
    }
    fn details(&mut self, path: &Path) -> Result<Details, Error> {
        Local.details(path)
    }
    fn list(&mut self, path: &Path) -> Result<Vec<Item>, Error> {
        Local.list(path)
    }
    fn open(&mut self, path: &Path) -> Result<Box<dyn SourceFile>, Error> {
        Local.open(path)
    }
    fn remove(&mut self, path: &Path) -> Result<(), Error> {
        Err(Error::new(Kind::Failed, format!("{} was to be deleted", path.display())))
    }
    fn resolve(&mut self, path: &Path) -> Result<PathBuf, Error> {
        Local.resolve(path)
    }
}

/// Keeps how far it is said to be.
#[derive(Default)]
struct Reports(Vec<(u64, u64)>);

impl Hooks for Reports {
    fn conflict(&mut self, from: &Path, _: &Path, _: bool) -> (Choice, bool) {
        panic!("asked about {}", from.display())
    }
    fn error(&mut self, path: &Path, error: &Error) -> Answer {
        panic!("{}: {error}", path.display())
    }
    fn untrashable(&mut self, path: &Path) -> bool {
        panic!("no trash for {}", path.display())
    }
    fn progress(&mut self, done: u64, total: u64, _: &Path) {
        self.0.push((done, total));
    }
    fn is_cancelled(&mut self) -> bool {
        false
    }
    fn upload_conflict(&mut self, _: &Path, _: bool) -> Choice {
        Choice::Cancel
    }
}

/// A new folder for one test.
fn folder(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("quoin-{name}-{}", std::process::id()));
    std::fs::create_dir(&root).expect("a folder");
    root
}

#[test]
fn deleting_there_deletes_nothing_here() {
    let root = folder("elsewhere");
    let file = root.join("same name");
    std::fs::write(&file, "ours").expect("a file");
    for job in [Job::Delete, Job::Trash] {
        let sources = [file.clone()];
        let settings = Settings::default();
        let outcome = fs::run(&mut Elsewhere, job, &sources, &mut Reports::default(), &settings);
        assert_eq!(outcome.result.map_err(|why| why.kind), Err(Kind::NotSupported));
        assert!(file.exists());
    }
    std::fs::remove_dir_all(&root).expect("cleaned up");
}

#[test]
fn progress_ends_where_it_said_it_would() {
    let root = folder("progress");
    let (from, into) = (root.join("from"), root.join("into"));
    std::fs::create_dir_all(from.join("inner")).expect("folders");
    std::fs::create_dir(&into).expect("a folder");
    std::fs::write(from.join("a"), [0; 1000]).expect("a file");
    std::fs::write(from.join("inner/b"), [0; 234]).expect("a file");
    let mut reports = Reports::default();
    let job = Job::Copy { into: &into };
    let outcome = fs::run(&mut Local, job, &[from], &mut reports, &Settings::default());
    assert_eq!(outcome.result, Ok(()));
    assert_eq!(reports.0.first(), Some(&(0, 1234)));
    assert_eq!(reports.0.last(), Some(&(1234, 1234)));
    std::fs::remove_dir_all(&root).expect("cleaned up");
}

#[test]
fn it_is_known_when_a_file_was_made() {
    let root = folder("made");
    let made = std::fs::metadata(&root).and_then(|found| found.created());
    // Not every file system knows.
    let made = made.ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok());
    let made = made.and_then(|time| i64::try_from(time.as_nanos()).ok());
    assert_eq!(fs::info(&root).expect("it is there").btime_ns, made);
    std::fs::remove_dir_all(&root).expect("cleaned up");
}
