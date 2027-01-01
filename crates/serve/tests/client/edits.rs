//! Files of another machine that are edited here: the C version's cases, without a window.

use std::fs::File;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, SystemTime};

use base::{Choice, Kind};
use client::{EditNews, Edits, Opener, Patience, Report, Saving, Settle, Task};
use proto::Question;

use crate::common::{Desk, PATIENCE, wait_until};

const DAY: Duration = Duration::from_hours(24);

fn patience() -> Patience {
    let short = Duration::from_millis(300);
    Patience {
        look: Duration::from_millis(20),
        survey: Duration::from_millis(40),
        start: short,
        drop: short,
        unseen: short,
        retry: Duration::from_millis(20),
        retry_max: Duration::from_millis(100),
        ..Patience::default()
    }
}

/// A program that has the file open.
struct Holder(Child);

impl Holder {
    fn of(path: &Path) -> Self {
        let file = File::open(path).expect("a file");
        let mut sleep = Command::new("sleep");
        sleep.arg("60").stdin(file).stdout(Stdio::null()).stderr(Stdio::null());
        Self(sleep.spawn().expect("a program"))
    }
}

impl Drop for Holder {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
}

struct Editing<'a> {
    desk: &'a Desk,
    edits: Edits,
    news: Receiver<EditNews>,
}

impl<'a> Editing<'a> {
    fn new(desk: &'a Desk, patience: Patience) -> Self {
        let (tell, news) = channel();
        let edits = Edits::start(&desk.tools, patience, move |news| drop(tell.send(news)));
        Self { desk, edits: edits.expect("a thread"), news }
    }

    /// Opens a file as the window does.
    fn open(&self, path: &str, is_drop: bool) -> (Option<u64>, PathBuf) {
        self.open_with(path, Opener { name: "Opener".into(), program: None, is_drop })
    }

    fn open_with(&self, path: &str, opener: Opener) -> (Option<u64>, PathBuf) {
        let asked = self.desk.there(path);
        let folder = self.edits.new_folder().expect("a folder");
        let done = self.desk.quietly(Task::Fetch(vec![(asked.clone(), folder)]));
        let fetched = done.fetched.first().expect("a file");
        (self.edits.watch(&asked, fetched, opener), fetched.here.clone())
    }

    /// The first news that `is_it`.
    fn hear(&self, what: &str, mut is_it: impl FnMut(&EditNews) -> bool) -> EditNews {
        loop {
            let news = self.news.recv_timeout(PATIENCE);
            let news = news.unwrap_or_else(|_silence| panic!("it never came: {what}"));
            if is_it(&news) {
                return news;
            }
        }
    }

    fn hear_saving(&self, wanted: &Saving) {
        self.hear(
            &format!("{wanted:?}"),
            |news| matches!(news, EditNews::Saving(_, how) if how == wanted),
        );
    }

    fn ends(&self) {
        wait_until("all are closed", || self.edits.list().is_empty());
    }

    /// Those that an earlier one left.
    fn unsent(&self) -> usize {
        let news = self.hear("unsent ones", |news| matches!(news, EditNews::Unsent(_)));
        if let EditNews::Unsent(all) = news { all.len() } else { 0 }
    }
}

fn save(copy: &Path, text: &str) {
    std::thread::sleep(Duration::from_millis(20)); // for another time of change
    // Whole, as editors do: two looks at it are so close together here that half of a slow write would count.
    let whole = copy.with_extension("whole");
    std::fs::write(&whole, text).expect("written");
    std::fs::rename(whole, copy).expect("it can be saved");
}

fn mode(path: &Path) -> u32 {
    path.metadata().expect("it is there").permissions().mode() & 0o777
}

/// A copy that was saved, but couldn't be sent, by a Quoin that has ended.
fn leave_unsent(desk: &Desk, path: &str) {
    desk.machine.put(path, "there");
    let editing = Editing::new(desk, patience());
    let (id, copy) = editing.open(path, false);
    assert!(id.is_some());
    let connection = desk.tools.machines.connect(&crate::common::host("ws")).expect("one");
    desk.machine.put("mode", "deny");
    desk.machine.signal("-KILL");
    let has_ended = || matches!(connection.state(), client::State::Ended(_));
    wait_until("the end of the connection", has_ended);
    save(&copy, "here");
    editing.hear_saving(&Saving::Waits);
    drop(editing);
    std::fs::remove_file(desk.machine.at("mode")).expect("it was there");
}

#[test]
fn what_is_saved_goes_back() {
    let desk = Desk::new();
    let machine = &desk.machine;
    machine.put("data/notes.txt", "notes");
    let editing = Editing::new(&desk, Patience { start: Duration::from_secs(20), ..patience() });
    editing.edits.set_windows(true);
    let (id, copy) = editing.open("data/notes.txt", false);
    let id = id.expect("it is watched");
    let holder = Holder::of(&copy);
    assert_eq!((mode(&copy), mode(copy.parent().expect("a folder"))), (0o600, 0o700));
    let label = editing.edits.list().first().map(client::Edited::label);
    assert_eq!(label.as_deref(), Some("notes.txt on ws (Opener)"));
    assert_eq!(editing.edits.copy_of(&desk.there("data/notes.txt")), Some(copy.clone()));
    assert_eq!(editing.edits.copy_of(&desk.here("data/notes.txt")), None);

    save(&copy, "edited");
    editing.hear_saving(&Saving::Saved(None));
    assert_eq!(machine.text("data/notes.txt"), "edited");

    // It changed there, too.
    std::thread::sleep(Duration::from_millis(20));
    machine.put("data/notes.txt", "theirs");
    save(&copy, "mine");
    editing.hear_saving(&Saving::Asks);
    editing.hear("the question", |news| {
        matches!(news, EditNews::Report(_, Report::Question(Question::Upload { .. })))
    });
    assert_eq!(machine.text("data/notes.txt"), "theirs");
    editing.edits.answer(id, Choice::KeepBoth);
    editing.hear_saving(&Saving::Saved(Some("notes (1).txt".into())));
    let both = (machine.text("data/notes.txt"), machine.text("data/notes (1).txt"));
    assert_eq!(both, ("theirs".into(), "mine".into()));
    let names = editing.edits.names_in(&desk.there("data"));
    assert_eq!(names, ["notes.txt", "notes (1).txt"].map(Into::into).into());
    // From now on, that is the one.
    save(&copy, "third");
    editing.hear_saving(&Saving::Saved(None));
    assert_eq!(machine.text("data/notes (1).txt"), "third");

    // Decided against: not sent, and not asked again before it is saved again.
    std::thread::sleep(Duration::from_millis(20));
    machine.put("data/notes (1).txt", "theirs");
    save(&copy, "fourth");
    editing.hear_saving(&Saving::Asks);
    editing.edits.cancel(id);
    editing.hear_saving(&Saving::Declined);
    std::thread::sleep(Duration::from_millis(200));
    let asks = |news| matches!(news, EditNews::Saving(..));
    assert!(!editing.news.try_iter().any(asks));
    assert_eq!(machine.text("data/notes (1).txt"), "theirs");

    editing.edits.set_windows(false);
    let news = editing.hear("that it goes on", |news| matches!(news, EditNews::GoesOn(_)));
    assert_eq!(news, EditNews::GoesOn(editing.edits.list()));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(editing.edits.list().len(), 1, "it is still open");
    drop(holder);
    editing.ends();
}

#[test]
fn what_a_lost_connection_cut_off_is_sent_again() {
    let desk = Desk::new();
    desk.machine.put("cut.txt", "1");
    let editing = Editing::new(&desk, Patience { start: Duration::from_secs(20), ..patience() });
    let (id, copy) = editing.open("cut.txt", false);
    std::thread::sleep(Duration::from_millis(20));
    desk.machine.put("cut.txt", "theirs");
    save(&copy, "mine");
    // It is on its way as long as it asks.
    editing.hear_saving(&Saving::Asks);
    desk.machine.signal("-KILL");
    let id = id.expect("it is watched");
    editing.edits.answer(id, Choice::Replace);
    editing.hear_saving(&Saving::Waits);
    editing.hear_saving(&Saving::Asks);
    editing.edits.answer(id, Choice::Replace);
    editing.hear_saving(&Saving::Saved(None));
    assert_eq!(desk.machine.text("cut.txt"), "mine");
}

#[test]
fn a_file_is_known_by_its_link_and_by_itself() {
    let desk = Desk::new();
    desk.machine.put("real.txt", "1");
    desk.machine.put("other.txt", "1");
    std::os::unix::fs::symlink("real.txt", desk.machine.at("link.txt")).expect("a link");
    let editing = Editing::new(&desk, long_unseen());
    let (id, copy) = editing.open("link.txt", false);
    let id = id.expect("it is watched");
    let opener = || Opener { name: "Opener".into(), program: None, is_drop: false };
    for name in ["link.txt", "real.txt"] {
        let place = desk.there(name);
        assert_eq!(editing.edits.copy_of(&place).as_ref(), Some(&copy), "{name}");
        assert_eq!(editing.edits.open_again(&place, opener()), Some((id, copy.clone())), "{name}");
    }
    let other = desk.there("other.txt");
    assert_eq!(editing.edits.copy_of(&other), None);
    assert_eq!(editing.edits.open_again(&other, opener()), None);
}

#[test]
fn a_closed_file_ends_it_without_a_word() {
    let desk = Desk::new();
    desk.machine.put("held.txt", "held");
    let editing = Editing::new(&desk, patience());
    let (_, copy) = editing.open("held.txt", false);
    let holder = Holder::of(&copy);
    std::thread::sleep(Duration::from_millis(800)); // longer than a program has to be seen
    assert_eq!(editing.edits.list().len(), 1);
    drop(holder);
    editing.edits.set_windows(false);
    editing.ends();
    assert!(!editing.news.try_iter().any(|news| matches!(news, EditNews::GoesOn(_))));
}

#[test]
fn a_program_that_is_never_seen_is_waited_for_as_long_as_a_window_is_open() {
    let desk = Desk::new();
    desk.machine.put("unseen.txt", "1");
    let editing = Editing::new(&desk, patience());
    let (_, copy) = editing.open("unseen.txt", false);
    std::thread::sleep(Duration::from_millis(800));
    save(&copy, "2");
    editing.hear_saving(&Saving::Saved(None));
    assert_eq!(editing.edits.list().len(), 1);
    editing.edits.set_windows(false);
    editing.ends();
}

#[test]
fn a_started_program_counts_by_its_process() {
    let desk = Desk::new();
    desk.machine.put("process.txt", "1");
    let editing = Editing::new(&desk, patience());
    let (id, _) = editing.open("process.txt", false);
    // It read the file, and holds nothing.
    let holder = Holder::of(Path::new("/dev/null"));
    editing.edits.launched(id.expect("it is watched"), holder.0.id());
    editing.edits.set_windows(false);
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(editing.edits.list().len(), 1);
    drop(holder);
    // Its name may run elsewhere: another test's. That only makes it last longer.
    drop(editing);
}

/// A program that ended before anybody looked, and maybe left another one running. `name`: under which
/// it would be found.
fn ended_at_once(name: &str, leaves: &str) -> (Opener, u32) {
    let mut shell = Command::new("sh");
    shell.args(["-c", leaves]).process_group(0);
    let mut shell = shell.stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("a program");
    shell.wait().expect("it ends");
    (Opener { name: "Viewer".into(), program: Some(name.into()), is_drop: false }, shell.id())
}

/// Longer than the test: how long a file would be waited for if its program were never found.
fn long_unseen() -> Patience {
    Patience { unseen: Duration::from_mins(10), ..patience() }
}

#[test]
fn a_program_that_closed_before_it_was_seen_keeps_nothing_open() {
    for is_again in [false, true] {
        let desk = Desk::new();
        desk.machine.put("glance.txt", "1");
        let editing = Editing::new(&desk, long_unseen());
        let (opener, process) = ended_at_once("no-such-viewer", "true");
        let id = if is_again {
            // At first with a program that isn't known.
            editing.open("glance.txt", false);
            let place = desk.there("glance.txt");
            editing.edits.open_again(&place, opener).map(|(id, _)| id)
        } else {
            editing.open_with("glance.txt", opener).0
        };
        editing.edits.launched(id.expect("it is watched"), process);
        std::thread::sleep(Duration::from_millis(800));
        assert_eq!(editing.edits.list().len(), 1, "with a window open, a late save goes back");
        editing.edits.set_windows(false);
        editing.ends();
        assert!(!editing.news.try_iter().any(|news| matches!(news, EditNews::GoesOn(_))));
    }
}

#[test]
fn a_program_that_may_have_handed_the_file_on_is_waited_for() {
    let desk = Desk::new();
    let editing = Editing::new(&desk, long_unseen());
    // It left something running; its name runs elsewhere; it can't be known by its name.
    let own = std::env::current_exe().expect("this test");
    let own = own.file_name().and_then(|name| name.to_str()).expect("a name");
    let cases = [("no-such-viewer", "sleep 20 &"), (own, "true"), ("sh", "true")];
    for (at, (name, leaves)) in cases.into_iter().enumerate() {
        let file = format!("{at}.txt");
        desk.machine.put(&file, "1");
        let (opener, process) = ended_at_once(name, leaves);
        let (id, _) = editing.open_with(&file, opener);
        editing.edits.launched(id.expect("it is watched"), process);
    }
    editing.edits.set_windows(false);
    std::thread::sleep(Duration::from_millis(800));
    let left: Vec<_> = editing.edits.list().into_iter().map(|of| of.name).collect();
    assert_eq!(left, ["0.txt", "1.txt", "2.txt"]);
}

#[test]
fn a_dropped_copy_is_sent_if_it_changes() {
    let desk = Desk::new();
    desk.machine.put("read.txt", "up");
    desk.machine.put("quick.txt", "1");
    let editing = Editing::new(&desk, patience());
    editing.open("read.txt", true);
    editing.ends();
    assert_eq!(desk.machine.text("read.txt"), "up");
    let (_, copy) = editing.open("quick.txt", true);
    save(&copy, "2");
    editing.hear_saving(&Saving::Saved(None));
    editing.ends();
    assert_eq!(desk.machine.text("quick.txt"), "2");
}

#[test]
fn what_could_not_be_sent_is_offered_the_next_time() {
    let desk = Desk::new();
    leave_unsent(&desk, "left.txt");
    let first = Editing::new(&desk, patience());
    assert_eq!(first.unsent(), 1);
    // Another Quoin doesn't touch it meanwhile.
    let other = Editing::new(&desk, patience());
    std::thread::sleep(Duration::from_millis(200));
    assert!(other.news.try_recv().is_err());
    first.edits.settle(Settle::Later);
    drop(first);
    let again = Editing::new(&desk, patience());
    assert_eq!(again.unsent(), 1);
    again.edits.settle(Settle::Send);
    again.hear_saving(&Saving::Saved(None));
    again.ends();
    assert_eq!(desk.machine.text("left.txt"), "here");
}

#[test]
fn what_is_discarded_is_not_offered_again() {
    let desk = Desk::new();
    leave_unsent(&desk, "other.txt");
    let editing = Editing::new(&desk, patience());
    assert_eq!(editing.unsent(), 1);
    editing.edits.settle(Settle::Discard);
    let settled = desk.machine.at("cache/quoin/remote");
    let records = || {
        let files = std::fs::read_dir(&settled).expect("the cache").flatten();
        let records = files.filter(|file| file.path().extension().is_some_and(|end| end == "ini"));
        records.map(|file| std::fs::read_to_string(file.path()).unwrap_or_default()).collect()
    };
    let before: Vec<String> = records();
    wait_until("that it is noted", || records() != before);
    drop(editing);
    // Nor deleted, however old: it is the only one with what was written.
    let old = SystemTime::now().checked_sub(DAY * 30).expect("a time");
    let mut copies = Vec::new();
    for entry in std::fs::read_dir(&settled).expect("the cache").flatten() {
        File::open(entry.path()).expect("one").set_modified(old).expect("its owner may");
        copies.push(entry.path().join("other.txt"));
    }
    let next = Editing::new(&desk, patience());
    std::thread::sleep(Duration::from_millis(300));
    assert!(next.news.try_recv().is_err());
    assert_eq!(desk.machine.text("other.txt"), "there");
    let left: Vec<_> = copies.iter().filter_map(|copy| std::fs::read(copy).ok()).collect();
    assert_eq!(left, [b"here"]);
}

#[test]
fn nothing_goes_to_another_machine_of_that_name() {
    let desk = Desk::new();
    leave_unsent(&desk, "elsewhere.txt");
    let cache = desk.machine.at("cache/quoin/remote");
    for file in std::fs::read_dir(cache).expect("the cache").flatten() {
        if file.path().extension().is_some_and(|end| end == "ini") {
            let text = std::fs::read_to_string(file.path()).expect("a record");
            let text = text.replace("MachineId=", "MachineId=f");
            std::fs::write(file.path(), text).expect("a record");
        }
    }
    let editing = Editing::new(&desk, patience());
    assert_eq!(editing.unsent(), 1);
    editing.edits.settle(Settle::Send);
    let news =
        editing.hear("the refusal", |news| matches!(news, EditNews::Saving(_, Saving::Refused(_))));
    let EditNews::Saving(file, how) = news else { return };
    let status = "Not uploaded: elsewhere.txt (ws is a different machine now)";
    assert_eq!(how.status(&file, "12:00"), status);
    assert!(how.notice(&file).is_some_and(|notice| !notice.is_passing));
    editing.ends();
    assert_eq!(desk.machine.text("elsewhere.txt"), "there");
}

#[test]
fn a_copy_that_nobody_watches_is_read_only() {
    let desk = Desk::new();
    desk.machine.put("f.txt", "1");
    let editing = Editing::new(&desk, patience());
    // Not in a folder that was made for it.
    let folder = desk.machine.folder("somewhere");
    let asked = desk.there("f.txt");
    let done = desk.quietly(Task::Fetch(vec![(asked.clone(), folder)]));
    let fetched = done.fetched.first().expect("a file");
    assert_eq!(editing.edits.watch(&asked, fetched, Opener::default()), None);
    assert_eq!(mode(&fetched.here), 0o400);
    assert_eq!(editing.edits.list(), []);
}

#[test]
fn old_copies_are_deleted() {
    let desk = Desk::new();
    let machine = &desk.machine;
    machine.put("done.txt", "x");
    let editing = Editing::new(&desk, patience());
    let (_, copy) = editing.open("done.txt", true);
    editing.ends();
    drop(editing);
    let done = copy.parent().expect("a folder").to_owned();
    let record = done.with_extension("ini");
    let old = SystemTime::now().checked_sub(DAY * 10).expect("a time");
    let age = |path: &Path| File::open(path).and_then(|file| file.set_modified(old));
    machine.put("cache/quoin/remote/old/f.txt", "x");
    machine.put("cache/quoin/remote/young/f.txt", "x");
    age(&machine.at("cache/quoin/remote/old")).expect("its age");
    let gone = |path: &Path| !path.exists();

    let next = Editing::new(&desk, patience());
    wait_until("the old one is gone", || gone(&machine.at("cache/quoin/remote/old")));
    assert!(!gone(&done) && !gone(&record), "it isn't old yet");
    drop(next);
    age(&record).expect("its age");
    let _next = Editing::new(&desk, patience());
    wait_until("the finished one is gone", || gone(&record) && gone(&done));
    assert!(machine.has("cache/quoin/remote/young/f.txt"));
}

#[test]
fn a_save_that_goes_on_is_sent_at_its_end() {
    let desk = Desk::new();
    desk.machine.put("long.txt", "");
    let slower = Patience { look: Duration::from_millis(200), ..patience() };
    let editing = Editing::new(&desk, slower);
    let (_, copy) = editing.open("long.txt", false);
    // Longer than a look, but never two looks without a change.
    let mut text = String::new();
    for _ in 0..200 {
        text.push('x');
        std::fs::write(&copy, &text).expect("it can be saved");
        std::thread::sleep(Duration::from_millis(5));
    }
    editing.hear_saving(&Saving::Sends);
    editing.hear_saving(&Saving::Saved(None));
    assert_eq!(desk.machine.text("long.txt"), text);
    assert!(!editing.news.try_iter().any(|news| matches!(news, EditNews::Saving(..))));
}

#[test]
fn a_failure_is_told_once() {
    let desk = Desk::new();
    desk.machine.put("ro/f.txt", "1");
    let editing = Editing::new(&desk, patience());
    let (_, copy) = editing.open("ro/f.txt", false);
    std::fs::remove_dir_all(desk.machine.at("ro")).expect("it was there");
    save(&copy, "2");
    editing.hear("the failure", |news| {
        matches!(news, EditNews::Saving(_, Saving::Failed(why)) if why.kind != Kind::Cancelled)
    });
    std::thread::sleep(Duration::from_millis(200));
    assert!(!editing.news.try_iter().any(|news| matches!(news, EditNews::Saving(..))));
    desk.machine.put("ro/f.txt", "1");
    save(&copy, "3");
    editing.hear("another try", |news| matches!(news, EditNews::Saving(_, Saving::Sends)));
}
