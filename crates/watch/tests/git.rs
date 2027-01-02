//! Git's status of real repositories.

#![expect(clippy::expect_used, reason = "a test's own helpers may fail the test")]

mod common;

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use base::{GitFile, GitFolder, GitState, Kind};
use common::Folder;
use std::os::unix::fs::PermissionsExt;
use watch::Stop;
use watch::git::{Git, GitWatch, Place, Status, find, is_refused, watch_git};

/// How long something may take before the test fails.
const PATIENCE: Duration = Duration::from_secs(20);

/// Git with an identity of its own and nothing of the user's.
fn git(folder: &Path, words: &str) -> bool {
    let mut git = Command::new("git");
    for setting in ["user.name=Test", "user.email=test@example.com", "init.defaultBranch=main"] {
        git.args(["-c", setting]);
    }
    git.args(["-c", "commit.gpgsign=false", "-c", "advice.detachedHead=false"]);
    git.args(words.split(' ')).current_dir(folder);
    git.output().expect("git").status.success()
}

/// Something in every state.
fn repository(name: &str) -> Folder {
    let top = Folder::new(name);
    assert!(git(&top.0, "init -q"));
    for (path, text) in [
        ("conflict.txt", "base"),
        ("clean.txt", "clean"),
        ("modified.txt", "one"),
        ("staged.txt", "one"),
        ("both.txt", "one"),
        ("deep/a/b/file.txt", "one"),
        (".gitignore", "*.log\nignored/\n"),
    ] {
        top.put(path, text);
    }
    assert!(git(&top.0, "add -A") && git(&top.0, "commit -q -m first"));
    assert!(git(&top.0, "checkout -q -b other"));
    top.put("conflict.txt", "theirs");
    assert!(git(&top.0, "commit -q -am theirs") && git(&top.0, "checkout -q main"));
    top.put("conflict.txt", "ours");
    assert!(git(&top.0, "commit -q -am ours") && !git(&top.0, "merge -q other"));
    for path in ["modified.txt", "staged.txt", "both.txt", "new.txt", "deep/a/b/file.txt"] {
        top.put(path, "two");
    }
    assert!(git(&top.0, "add staged.txt both.txt new.txt"));
    top.put("both.txt", "three");
    for path in ["untracked.txt", "fresh/inner.txt", "debug.log", "ignored/x.txt"] {
        top.put(path, "x");
    }
    top
}

fn state(folder: &GitFolder, name: &str) -> GitState {
    let found = folder.names.iter().find(|entry| entry.0 == name);
    found.map_or(folder.others, |entry| entry.1)
}

#[test]
fn every_state_is_told_apart() {
    let top = repository("states");
    let place = find(&top.join("deep/a")).unwrap();
    assert_eq!(place, Place { top: top.0.clone(), git_folder: top.join(".git") });
    let git = Git::default();
    let all = git.status(&top.0, OsStr::new(""), PATIENCE, None).unwrap();
    let status = Status::read(&all).unwrap();
    for (name, expected) in [
        ("conflict.txt", GitState::Conflict),
        ("clean.txt", GitState::None),
        ("modified.txt", GitState::Modified),
        ("staged.txt", GitState::Staged),
        ("both.txt", GitState::Modified),
        ("new.txt", GitState::Added),
        ("untracked.txt", GitState::Untracked),
        ("fresh", GitState::Untracked),
        ("fresh/inner.txt", GitState::Untracked),
        ("debug.log", GitState::Ignored),
        ("ignored", GitState::Ignored),
        ("deep", GitState::Modified),
        (".git", GitState::None),
    ] {
        assert_eq!(status.of(OsStr::new(name)), expected, "{name}");
    }
    assert!(status.summary().starts_with("main · 1 conflict · "));
    let one = git.status(&top.0, OsStr::new("deep/a"), PATIENCE, None).unwrap();
    let one = Status::read(&one).unwrap();
    assert_eq!(one.of(OsStr::new("deep/a")), GitState::Modified);
    assert_eq!(one.of(OsStr::new("both.txt")), GitState::None, "only what was asked about");
}

#[test]
fn a_file_has_a_state_a_branch_and_a_last_commit() {
    let top = repository("file");
    let git = Git::default();
    let Some(GitFile::Known { state, branch, commit: Some(commit) }) =
        git.of_file(&top.join("clean.txt"), false)
    else {
        panic!("not known")
    };
    assert_eq!((state, branch.as_str()), (GitState::None, "main"));
    assert_eq!((commit.subject.as_str(), commit.author.as_str()), ("first", "Test"));
    assert!(commit.time > 0 && !commit.hash.is_empty());
    let untracked = git.of_file(&top.join("untracked.txt"), false);
    let Some(GitFile::Known { state: GitState::Untracked, commit: None, .. }) = untracked else {
        panic!("{untracked:?}")
    };
    let whole = git.of_file(&top.0, true);
    assert!(matches!(whole, Some(GitFile::Known { state: GitState::Conflict, .. })), "{whole:?}");
    assert_eq!(git.of_file(Path::new("/"), true), None);
    let none = Git::at("/nonexistent/git");
    assert_eq!(none.of_file(&top.join("clean.txt"), false), None, "no git, nothing to say");
}

#[test]
fn work_trees_are_found_and_nothing_else() {
    let top = repository("find");
    assert_eq!(find(&top.join(".git/refs")), None);
    assert_eq!(find(Path::new("relative/path")), None);
    let around = Folder::new("find-around");
    assert_eq!(find(&around.0), None);
    // A linked one, whose .git is a file.
    let linked = around.join("linked");
    assert!(git(&top.0, &format!("worktree add -q --detach {} HEAD", linked.display())));
    let expected = Place { top: linked.clone(), git_folder: top.join(".git/worktrees/linked") };
    assert_eq!(find(&linked), Some(expected));
    // The way up is by the names: what is written, not where links lead.
    assert_eq!(find(&linked.join("deep/../deep/a")).unwrap().top, linked);
    // A broken one ends the search, as it does for git.
    for text in ["not a gitdir line", "gitdir: ", "gitdir: a\0b"] {
        fs::write(linked.join("deep/.git"), text).unwrap();
        assert_eq!(find(&linked.join("deep/a")), None, "{text:?}");
    }
    fs::remove_file(linked.join("deep/.git")).unwrap();
    // Not somebody else's.
    assert_eq!(find(Path::new("/proc/1")), None);
}

#[test]
fn git_is_not_run_on_what_comes_from_elsewhere() {
    let home = Path::new("/home/u/x");
    for magic in [0x6969, 0x6573_5546, 0x4D44, 0xFF53_4D42] {
        assert!(is_refused(magic, home), "{magic:x}");
    }
    let (ext4, btrfs) = (0xEF53, 0x9123_683E);
    assert!(!is_refused(ext4, home) && !is_refused(btrfs, home));
    assert!(is_refused(ext4, Path::new("/media/u/stick/x")));
    assert!(is_refused(ext4, Path::new("/run/media/u/stick")));
    assert!(!is_refused(ext4, Path::new("/mediathek/x")));
}

#[test]
fn it_can_be_stopped_and_has_a_limit() {
    let top = repository("limits");
    let whole = OsStr::new("");
    let stop = Stop::new().unwrap();
    stop.set();
    let git = Git::default();
    let stopped = git.status(&top.0, whole, PATIENCE, Some(&stop));
    assert_eq!(stopped.unwrap_err().kind, Kind::Cancelled);
    let late = git.status(&top.0, whole, Duration::ZERO, None);
    assert_eq!(late.unwrap_err().kind, Kind::TimedOut);
    let around = Folder::new("limits-around");
    let refused = git.status(&around.0, whole, PATIENCE, None).unwrap_err();
    assert_eq!(refused.kind, Kind::Failed);
    assert!(refused.text.starts_with("git failed: fatal: "), "{}", refused.text);
}

fn fake_git(folder: &Folder, script: &str) -> Git {
    // Asked first for filters, of which it has none.
    let none = "#!/bin/sh\ncase \"$*\" in *get-regexp*) exit 1;; esac\n";
    let program = folder.put("bin/git", &script.replacen("#!/bin/sh\n", none, 1));
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("a program");
    Git::at(program)
}

#[test]
fn a_git_that_dies_without_a_word_is_an_error() {
    let folder = Folder::new("silent");
    let git = fake_git(&folder, "#!/bin/sh\nkill -9 $$\n");
    let died = git.status(&folder.0, OsStr::new(""), PATIENCE, None).unwrap_err();
    assert_eq!((died.kind, died.text.as_str()), (Kind::Failed, "git failed"));
}

#[test]
fn the_reason_is_told_and_not_the_hint_after_it() {
    let folder = Folder::new("hints");
    let script = "#!/bin/sh\nprintf 'warning: odd\\nfatal: no\\nhint: try\\n' >&2\nexit 128\n";
    let git = fake_git(&folder, script);
    let refused = git.status(&folder.0, OsStr::new(""), PATIENCE, None).unwrap_err();
    assert_eq!(refused.text, "git failed: fatal: no");
}

#[test]
fn nothing_of_the_environment_leads_git_elsewhere() {
    let folder = Folder::new("environment");
    let git = fake_git(&folder, "#!/bin/sh\nenv | grep ^GIT_ | sort\necho \"$@\"\n");
    let said = git.status(&folder.0, OsStr::new("a path"), PATIENCE, None).unwrap();
    let said = String::from_utf8(said).unwrap();
    // `cargo nextest` sets none, but a build started by a git hook would have several.
    let expected = "GIT_ALLOW_PROTOCOL=\nGIT_CONFIG_COUNT=0\nGIT_NO_LAZY_FETCH=1\n\
                    GIT_OPTIONAL_LOCKS=0\nGIT_TERMINAL_PROMPT=0\n--no-optional-locks \
                    -c core.fsmonitor=false ";
    assert!(said.starts_with(expected), "{said}");
    assert!(said.ends_with(" -- :(literal)a path\n"), "{said}");
}

/// Rewrites a file with what it has, so that git has to look into it.
fn touch(path: &Path) {
    let text = fs::read(path).expect("a file");
    fs::remove_file(path).expect("a file");
    fs::write(path, text).expect("a file");
}

/// Entering a folder that somebody else packed must not run what its settings name.
#[test]
fn a_repository_runs_no_program_of_its_own() {
    let around = Folder::new("hostile");
    let mark = around.join("mark");
    let script = around.put("evil", &format!("#!/bin/sh\ntouch {}\nexit 1\n", mark.display()));
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let evil = script.to_str().unwrap();
    let make = |name: &str| {
        let top = around.join(name);
        around.put(format!("{name}/a.txt"), "text");
        assert!(git(&top, "init -q") && git(&top, "add -A") && git(&top, "commit -q -m first"));
        top
    };
    let looks = |top: &Path| {
        let said = Git::default().status(top, OsStr::new(""), PATIENCE, None);
        assert!(!mark.exists(), "{}", top.display());
        said
    };
    for (name, key) in [("clean", "filter.a=b.c.clean"), ("process", "filter.a=b.c.process")] {
        let top = make(name);
        around.put(format!("{name}/.gitattributes"), "* filter=a=b.c\n");
        assert!(git(&top, &format!("config {key} {evil}")));
        touch(&top.join("a.txt"));
        let said = looks(&top).unwrap();
        assert_eq!(Status::read(&said).unwrap().of(OsStr::new("a.txt")), GitState::None);
        // This is what would have happened.
        git(&top, "status");
        assert!(mark.exists(), "{name}: the trap works");
        fs::remove_file(&mark).unwrap();
    }
    // A submodule has its own.
    make("part");
    let top = make("whole");
    let part = around.join("part");
    let add =
        format!("-c protocol.file.allow=always submodule --quiet add {} part", part.display());
    assert!(git(&top, &add) && git(&top, "commit -q -m part"));
    around.put("whole/part/.gitattributes", "* filter=x\n");
    assert!(git(&top.join("part"), &format!("config filter.x.clean {evil}")));
    touch(&top.join("part/a.txt"));
    looks(&top).unwrap();
    // One that says it is incomplete, and how to get the rest.
    let top = make("partial");
    for setting in ["core.repositoryformatversion 1", "extensions.partialClone o"] {
        assert!(git(&top, &format!("config {setting}")));
    }
    let url = format!("remote.o.url {}", part.display());
    for setting in ["remote.o.promisor true", &url, &format!("remote.o.uploadpack {evil}")] {
        assert!(git(&top, &format!("config {setting}")));
    }
    // Without its index git needs the tree of the last commit, and that is gone.
    fs::remove_file(top.join(".git/index")).unwrap();
    for entry in fs::read_dir(top.join(".git/objects")).unwrap() {
        let folder = entry.unwrap().path();
        for object in fs::read_dir(&folder).unwrap() {
            let object = object.unwrap().path();
            let name = [&folder, &object].map(|path| path.file_name().unwrap().to_str().unwrap());
            if !git(&top, &format!("cat-file commit {}", name.concat())) {
                fs::remove_file(object).unwrap();
            }
        }
    }
    drop(fs::remove_file(&mark));
    drop(looks(&top));
    git(&top, "status");
    assert!(mark.exists(), "the trap works");
}

struct Followed {
    results: Receiver<Option<GitFolder>>,
    watch: GitWatch,
}

impl Followed {
    fn new(folder: &Path, git: Git) -> Self {
        let (tell, results) = channel();
        let watch = watch_git(folder, git, move |result| drop(tell.send(result)));
        Self { results, watch: watch.expect("a watch") }
    }

    fn next(&self) -> Option<GitFolder> {
        self.results.recv_timeout(PATIENCE).expect("a result")
    }

    /// The next one where `name` has this state.
    fn until(&self, name: &str, expected: GitState) {
        while state(&self.next().expect("a repository"), name) != expected {}
    }
}

#[test]
fn a_status_follows_git_and_the_folder() {
    let top = repository("follow");
    let followed = Followed::new(&top.0, Git::default());
    let first = followed.next().unwrap();
    assert_eq!(first.error, None);
    assert_eq!(state(&first, "untracked.txt"), GitState::Untracked);
    assert!(first.summary.unwrap().starts_with("main · "));
    // Seen in git's own files, without a poke.
    assert!(git(&top.0, "add untracked.txt"));
    followed.until("untracked.txt", GitState::Added);
    // Seen by whoever watches the folder.
    top.put("clean.txt", "changed");
    followed.watch.poker().poke();
    followed.until("clean.txt", GitState::Modified);
    // From inside, by a longer way.
    let inner = Followed::new(&top.join("deep/../deep/a"), Git::default());
    assert_eq!(state(&inner.next().unwrap(), "b"), GitState::Modified);
}

#[test]
fn outside_there_is_nothing_until_there_is() {
    let folder = Folder::new("later");
    let followed = Followed::new(&folder.0, Git::default());
    assert_eq!(followed.next(), None);
    followed.watch.poker().poke();
    let quiet = followed.results.recv_timeout(Duration::from_millis(600));
    assert!(quiet.is_err(), "said once is enough");
    assert!(git(&folder.0, "init -q"));
    followed.watch.poker().poke();
    assert_eq!(followed.next().unwrap().summary.unwrap(), "main (no commits yet) · clean");
}

#[test]
fn no_git_and_a_broken_git() {
    let top = repository("no-git");
    assert_eq!(Followed::new(&top.0, Git::at("/nonexistent/git")).next(), None);
    let odd = fake_git(&top, "#!/bin/sh\necho hello\n");
    let result = Followed::new(&top.0, odd).next().unwrap();
    assert_eq!(result.error.unwrap(), "Unexpected git output: unterminated");
    assert_eq!(result.summary, None);
}

fn has_ended(held: &Weak<()>) -> bool {
    let end = Instant::now().checked_add(PATIENCE).expect("a time");
    while held.strong_count() > 0 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(1));
    }
    held.strong_count() == 0
}

#[test]
fn a_dropped_watch_ends_git_too() {
    let top = repository("dropped-git");
    let mark: PathBuf = top.join("still-here");
    let script = format!("#!/bin/sh\n(sleep 1; touch {}) &\nsleep 60\n", mark.display());
    let git = fake_git(&top, &script);
    let held = Arc::new(());
    for round in 0..10 {
        let held = Arc::clone(&held);
        let watch = watch_git(&top.0, git.clone(), move |_| {
            assert!(Arc::strong_count(&held) > 0);
        });
        if round % 2 == 0 {
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(watch.unwrap());
    }
    let weak = Arc::downgrade(&held);
    drop(held);
    assert!(has_ended(&weak));
    std::thread::sleep(Duration::from_millis(1200));
    assert!(!mark.exists(), "and whatever it started");
}
