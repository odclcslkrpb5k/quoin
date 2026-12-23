//! Connections from end to end: the window's side, a stand-in for ssh, and the real quoin-serve. The
//! C version's cases, and what is new here.

use std::ffi::OsString;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base::{Choice, Error, Kind, Scan, lock};
use client::{Connection, Ended, Machines, News, State, Times};
use fs::{Answer, Hooks, Job, Settings, Source as _};
use proto::Work;

use crate::common::{BUILD, Machine, PATIENCE, host, wait_until};

/// Connects, and waits until that has worked or not.
fn connect(machines: &Machines) -> Arc<Connection> {
    let connection = machines.connect(&host("ws")).expect("a connection");
    wait_until("an answer", || connection.state() != State::Connecting);
    connection
}

fn ready(machines: &Machines) -> Arc<Connection> {
    let connection = connect(machines);
    assert!(matches!(connection.state(), State::Ready(_)), "{:?}", connection.state());
    connection
}

fn ended(connection: &Connection) -> Ended {
    wait_until("the end", || matches!(connection.state(), State::Ended(_)));
    let State::Ended(ended) = connection.state() else { panic!("it goes on") };
    ended
}

fn watch(connection: &Connection, folder: &Path) -> (client::Watching, Receiver<News>) {
    let (tell, news) = channel();
    let tell = Mutex::new(tell);
    // Nobody may listen any more.
    let watching = connection.watch(folder, move |news| drop(lock(&tell).send(news)));
    (watching, news)
}

/// Waits for news that `is_it`.
fn hear(news: &Receiver<News>, what: &str, mut is_it: impl FnMut(&News) -> bool) {
    let started = Instant::now();
    while started.elapsed() < PATIENCE {
        if news.recv_timeout(PATIENCE).is_ok_and(|news| is_it(&news)) {
            return;
        }
    }
    panic!("it never came: {what}");
}

#[test]
fn the_first_connection_sends_the_server_over() {
    let there = Machine::new();
    there.put("data/a.txt", "aaa");
    let machines = there.machines(Times::default());
    let connection = ready(&machines);
    assert_eq!(there.runs(), 3, "it isn't there, it is sent, it is started");
    let mode = there.installed().metadata().expect("a file").permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    let State::Ready(met) = connection.state() else { panic!("it has ended") };
    assert_eq!(met.hello.home, there.home);
    assert_eq!(met.is_this_machine, !peer::machine_id().is_empty());

    let (watching, news) = watch(&connection, &there.at("data"));
    hear(&news, "the listing", |news| {
        matches!(news, News::Scan(Scan::Chunk { entries, .. })
            if entries.iter().any(|entry| entry.name == "a.txt"))
    });
    there.put("data/new", "n");
    hear(&news, "the change", |news| matches!(news, News::Scan(Scan::Change { .. })));
    let info = connection.info(&there.at("data/a.txt"), || false).expect("its details");
    assert_eq!(info.size, 3);

    // Without anybody who wants it, it ends, and so does the server.
    drop(machines);
    drop(connection);
    hear(&news, "the end", |news| matches!(news, News::Ended(_)));
    drop(watching);
    wait_until("the server's end", || !there.is_serving());

    let runs = there.runs();
    drop(ready(&there.machines(Times::default())));
    assert_eq!(there.runs(), runs + 1, "it is there now");
}

#[test]
fn another_build_is_replaced() {
    // Another version of the protocol, and another build with the same one.
    let (older, same) = (proto::VERSION.saturating_sub(1), proto::VERSION);
    for greeting in [format!("{older} {BUILD}"), format!("{same} someotherbuild")] {
        let there = Machine::new();
        let serve = there.put(
            &format!(".cache/quoin/serve/{BUILD}/quoin-serve"),
            format!("#!/bin/sh\necho 'QUOIN-SERVE {greeting}'\n"),
        );
        let runnable = std::fs::Permissions::from_mode(0o700);
        std::fs::set_permissions(&serve, runnable).expect("runnable");
        drop(ready(&there.machines(Times::default())));
        let size = |path: &Path| path.metadata().expect("a file").len();
        assert_eq!(size(&serve), size(Path::new(env!("CARGO_BIN_EXE_quoin-serve"))), "{greeting}");
    }
}

#[test]
fn a_server_that_will_not_start_is_sent_only_once() {
    let there = Machine::new();
    let mut ssh = there.ssh();
    ssh.serve = Some(there.put("broken", "#!/bin/sh\nexit 127\n"));
    let machines = Machines::new(ssh, Times::default(), |_, _| ());
    let ended = ended(&connect(&machines));
    assert!(ended.error.text.contains("didn't start after it was set up"), "{ended:?}");
    assert_eq!(there.runs(), 3);
}

#[test]
fn after_an_update_the_new_server_is_not_sent() {
    let there = Machine::new();
    let mut ssh = there.ssh();
    let serve =
        there.put("newer", "#!/bin/sh\necho 'quoin-serve 0123456789ab (protocol 4, Rust)'\n");
    std::fs::set_permissions(&serve, std::fs::Permissions::from_mode(0o700)).expect("runnable");
    ssh.serve = Some(serve);
    let machines = Machines::new(ssh, Times::default(), |_, _| ());
    let ended = ended(&connect(&machines));
    assert!(ended.error.text.contains("start it again"), "{ended:?}");
    assert!(!there.installed().exists());
}

#[test]
fn a_refusal_says_why() {
    let there = Machine::new();
    there.put("mode", "deny");
    let refused = ended(&connect(&there.machines(Times::default())));
    assert!(refused.error.text.contains("Permission denied") && refused.needs_login);

    // What a .bashrc prints is named, not skipped.
    there.put("mode", "noisy");
    let noisy = ended(&connect(&there.machines(Times::default())));
    assert!(noisy.error.text.contains("“Welcome to ws!”") && !noisy.needs_login, "{noisy:?}");

    there.put("mode", "hang");
    let times = Times { connect: Duration::from_millis(500), ..Times::default() };
    let started = Instant::now();
    let silent = ended(&connect(&there.machines(times)));
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(silent.error.kind, Kind::TimedOut);
}

#[test]
fn everybody_hears_of_a_killed_server() {
    let there = Machine::new();
    let machines = there.machines(Times::default());
    let connection = ready(&machines);
    let (_watching, news) = watch(&connection, &there.home);
    hear(&news, "the listing", |news| matches!(news, News::Scan(Scan::Chunk { .. })));
    there.signal("-KILL");
    hear(&news, "the end", |news| matches!(news, News::Ended(_)));
    let ended = ended(&connection);
    // Also those who come later.
    assert_eq!(connection.info(&there.home, || false).map_err(Ended::from), Err(ended.clone()));
    let (_late, news) = watch(&connection, &there.home);
    assert_eq!(news.try_recv(), Ok(News::Ended(ended)));
    // The next one is new.
    assert!(!Arc::ptr_eq(&connection, &ready(&machines)));
}

#[test]
fn a_silent_server_is_given_up() {
    let there = Machine::new();
    let times = Times {
        ping: Duration::from_millis(100),
        silence: Duration::from_millis(1000),
        ..Times::default()
    };
    let machines = there.machines(times);
    let connection = ready(&machines);
    std::thread::sleep(Duration::from_millis(1500));
    assert!(matches!(connection.state(), State::Ready(_)), "signs of life keep it");
    there.signal("-STOP");
    let started = Instant::now();
    let ended = ended(&connection);
    there.signal("-CONT");
    assert!(started.elapsed() < Duration::from_secs(4));
    assert!(ended.error.text.contains("No answer"), "{ended:?}");
}

/// How long this machine has slept, as far as the next test is concerned, in milliseconds.
static ASLEEP: AtomicU64 = AtomicU64::new(0);

#[test]
fn a_connection_ends_when_this_machine_slept() {
    let there = Machine::new();
    let times = Times {
        ping: Duration::from_millis(100),
        asleep: || Duration::from_millis(ASLEEP.load(Ordering::Relaxed)),
        ..Times::default()
    };
    let machines = there.machines(times);
    let connection = ready(&machines);
    ASLEEP.store(50, Ordering::Relaxed);
    std::thread::sleep(Duration::from_millis(300));
    assert!(matches!(connection.state(), State::Ready(_)), "a nap is no reason");
    ASLEEP.store(60_000, Ordering::Relaxed);
    assert!(ended(&connection).error.text.contains("asleep"));
}

#[test]
fn each_machine_has_one_connection_until_nobody_uses_it() {
    let there = Machine::new();
    let times = Times {
        ping: Duration::from_millis(50),
        unused: Duration::from_millis(600),
        ..Times::default()
    };
    let machines = there.machines(times);
    let connection = ready(&machines);
    let watching = watch(&connection, &there.home);
    assert!(Arc::ptr_eq(&connection, &ready(&machines)));
    let other = machines.connect(&host("ws2")).expect("a connection");
    assert!(!Arc::ptr_eq(&connection, &other));
    assert_eq!(machines.hosts(), ["ws", "ws2"]);
    ended(&other);
    assert!(matches!(connection.state(), State::Ready(_)), "it is used");
    drop(watching);
    ended(&connection);
}

/// Answers questions, and does something at a certain moment.
struct User<'a> {
    choice: Choice,
    conflicts: u32,
    uploads: Vec<bool>,
    errors: Vec<Error>,
    reports: u32,
    is_cancelled: bool,
    on_conflict: &'a dyn Fn(),
    /// Told how often it was called before.
    on_progress: &'a dyn Fn(u32) -> bool,
}

impl User<'_> {
    fn new(choice: Choice) -> Self {
        Self {
            choice,
            conflicts: 0,
            uploads: Vec::new(),
            errors: Vec::new(),
            reports: 0,
            is_cancelled: false,
            on_conflict: &|| (),
            on_progress: &|_| false,
        }
    }
}

impl Hooks for User<'_> {
    fn conflict(&mut self, _: &Path, _: &Path, _: bool) -> (Choice, bool) {
        self.conflicts += 1;
        (self.on_conflict)();
        (self.choice, false)
    }

    fn error(&mut self, _: &Path, error: &Error) -> Answer {
        self.errors.push(error.clone());
        Answer::Skip
    }

    fn untrashable(&mut self, _: &Path) -> bool {
        false
    }

    fn progress(&mut self, _: u64, _: u64, _: &Path) {
        self.is_cancelled |= (self.on_progress)(self.reports);
        self.reports += 1;
    }

    fn is_cancelled(&mut self) -> bool {
        self.is_cancelled
    }

    fn upload_conflict(&mut self, _: &Path, is_linked: bool) -> Choice {
        self.uploads.push(is_linked);
        self.choice
    }
}

/// More than may be on the way at once.
fn big() -> Vec<u8> {
    (0..3_u32 << 20)
        .map(|at| (at.wrapping_mul(7).wrapping_add(at >> 12)).to_le_bytes()[0])
        .collect()
}

/// Copies or moves from there to here.
fn bring(
    connection: &Connection,
    is_move: bool,
    from: &Path,
    into: &Path,
    user: &mut User<'_>,
) -> fs::Outcome {
    let mut source = connection.open_session(is_move).source(|| false);
    let job = if is_move { Job::Move { into } } else { Job::Copy { into } };
    fs::run(&mut source, job, &[from.to_owned()], user, &Settings::default())
}

/// Copies or moves from here to there.
fn send(
    connection: &Connection,
    is_move: bool,
    from: &[PathBuf],
    into: &Path,
    user: &mut User<'_>,
) -> (peer::Made, Result<(), Error>) {
    let shared = connection.share(from, is_move, None).expect("something to share");
    let (into, from_asker) = (into.to_owned(), Some(shared.session()));
    let work =
        if is_move { Work::Move { into, from_asker } } else { Work::Copy { into, from_asker } };
    connection.run(work, from, user)
}

#[test]
fn a_copy_from_there_is_whole() {
    let there = Machine::new();
    there.put("tree/big", big());
    let small = there.put("tree/small", "small");
    there.put("tree/empty", "");
    there.put("tree/sub/inner", "inner");
    let linked = there.put("tree/hl1", "linked");
    std::fs::hard_link(linked, there.at("tree/hl2")).expect("a link");
    std::os::unix::fs::symlink("small", there.at("tree/ln")).expect("a link");
    let old = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    let file = std::fs::File::options().write(true).open(&small).expect("a file");
    file.set_modified(old).expect("a time");
    let setuid = there.put("tree/suid", "#!/bin/sh\n");
    std::fs::set_permissions(&setuid, std::fs::Permissions::from_mode(0o4755)).expect("a mode");

    let machines = there.machines(Times::default());
    let connection = ready(&machines);
    let mut user = User::new(Choice::Skip);
    let done = bring(&connection, false, &there.at("tree"), &there.folder("dst"), &mut user);
    assert_eq!((done.result, done.created), (Ok(()), vec![OsString::from("tree")]));
    assert_eq!(user.errors, []);
    assert_eq!(std::fs::read(there.at("dst/tree/big")).expect("a file"), big());
    assert_eq!(there.text("dst/tree/small") + &there.text("dst/tree/sub/inner"), "smallinner");
    let of = |path: &str| there.at(path).symlink_metadata().expect("a file");
    assert_eq!(of("dst/tree/small").mtime(), 1_000_000_000);
    assert_eq!(of("dst/tree/hl1").ino(), of("dst/tree/hl2").ino());
    assert_eq!(of("dst/tree/suid").mode() & 0o7777, 0o755, "no setuid from elsewhere");
    let target = std::fs::read_link(there.at("dst/tree/ln")).expect("a link");
    assert_eq!(target, Path::new("small"));

    // Nothing half done is left: when it is cancelled,
    let big = there.at("tree/big");
    let mut user = User { on_progress: &|before| before == 2, ..User::new(Choice::Skip) };
    let done = bring(&connection, false, &big, &there.folder("dst2"), &mut user);
    assert_eq!(done.result.map_err(|why| why.kind), Err(Kind::Cancelled));
    assert!(!there.has_leftovers("dst2") && !there.has("dst2/big"));

    // or when the server dies.
    let kill = |before| {
        if before == 2 {
            there.signal("-KILL");
        }
        false
    };
    let mut user = User { on_progress: &kill, ..User::new(Choice::Skip) };
    bring(&connection, false, &big, &there.folder("dst3"), &mut user);
    assert_eq!(user.errors.len(), 1);
    assert!(!there.has_leftovers("dst3") && !there.has("dst3/big"));
}

#[test]
fn a_move_from_there_keeps_what_changed() {
    let there = Machine::new();
    there.put("far/a/same", "1");
    there.put("far/a/edited", "2");
    let near = there.folder("near");
    let machines = there.machines(Times::default());
    let connection = ready(&machines);
    let edit = |before| {
        if before == 0 {
            std::thread::sleep(Duration::from_millis(20)); // for another time of change
            there.put("far/a/edited", "edited");
        }
        false
    };
    let mut user = User { on_progress: &edit, ..User::new(Choice::Skip) };
    let done = bring(&connection, true, &there.at("far/a"), &near, &mut user);
    assert_eq!((done.result, user.errors.len()), (Ok(()), 1));
    assert!(there.has("near/a/same") && there.has("near/a/edited"));
    assert!(!there.has("far/a/same") && there.has("far/a/edited"));

    // Without a session for a move, nothing there can be deleted.
    let mut source = connection.open_session(false).source(|| false);
    let refused = source.remove(&there.at("far/a/edited")).map_err(|why| why.kind);
    assert_eq!(refused, Err(Kind::PermissionDenied));
}

#[test]
fn a_copy_to_there_asks_here() {
    let there = Machine::new();
    there.put("up/big", big());
    there.put("up/sub/inner", "inner");
    let (up, into) = (vec![there.at("up")], there.folder("there"));
    let machines = there.machines(Times::default());
    let connection = ready(&machines);
    let mut user = User::new(Choice::KeepBoth);
    let (made, result) = send(&connection, false, &up, &into, &mut user);
    assert_eq!((made.names, result), (vec![OsString::from("up")], Ok(())));
    assert_eq!((user.conflicts, user.errors.len()), (0, 0));
    assert!(user.reports > 0);
    assert_eq!(std::fs::read(there.at("there/up/big")).expect("a file"), big());

    let (made, result) = send(&connection, false, &up, &into, &mut user);
    assert_eq!((made.names, result), (vec![OsString::from("up (1)")], Ok(())));
    assert_eq!(user.conflicts, 1);

    // Cancelled before it begins to copy: the other side stops, and says so.
    let mut user = User { is_cancelled: true, ..User::new(Choice::Skip) };
    let (_, result) = send(&connection, false, &up, &there.folder("there2"), &mut user);
    assert_eq!(result.map_err(|why| why.kind), Err(Kind::Cancelled));
    assert!(!there.has_leftovers("there2"));
}

#[test]
fn a_move_to_there_keeps_what_changed() {
    let there = Machine::new();
    there.put("mv/a/same", "1");
    there.put("mv/a/edited", "2");
    there.put("mv/b", "3");
    there.put("moved/b", "old");
    let machines = there.machines(Times::default());
    let connection = ready(&machines);
    // While it asks about "b", before "a" is copied.
    let edit = || {
        std::thread::sleep(Duration::from_millis(20)); // for another time of change
        there.put("mv/a/edited", "edited");
    };
    let mut user = User { on_conflict: &edit, ..User::new(Choice::Replace) };
    let sources = [there.at("mv/b"), there.at("mv/a")];
    let (_, result) = send(&connection, true, &sources, &there.at("moved"), &mut user);
    assert_eq!((result, user.conflicts, user.errors.len()), (Ok(()), 1, 1));
    assert_eq!(there.text("moved/b"), "3");
    assert!(!there.has("mv/b") && !there.has("mv/a/same") && there.has("mv/a/edited"));
    assert!(there.has("moved/a/same") && there.has("moved/a/edited"));
}

#[test]
fn files_go_from_one_machine_to_another_through_this_one() {
    let (from, to) = (Machine::new(), Machine::new());
    from.put("mv/big", big());
    from.put("mv/sub/inner", "inner");
    let (machines_from, machines_to) =
        (from.machines(Times::default()), to.machines(Times::default()));
    let (giver, taker) = (ready(&machines_from), ready(&machines_to));
    let sources = [from.at("mv")];
    let shared = taker.share(&sources, true, Some(giver.open_session(true))).expect("a session");
    let work = Work::Move { into: to.folder("got"), from_asker: Some(shared.session()) };
    let mut user = User::new(Choice::Skip);
    let (_, result) = taker.run(work, &sources, &mut user);
    assert_eq!((result, user.errors), (Ok(()), vec![]));
    assert_eq!(std::fs::read(to.at("got/mv/big")).expect("a file"), big());
    assert_eq!(to.text("got/mv/sub/inner"), "inner");
    assert!(!from.has("mv"));
}

#[test]
fn a_third_machine_gets_nothing_else() {
    let there = Machine::new();
    there.put("job/f", "text");
    there.put("secret/s", "text");
    std::os::unix::fs::symlink("../secret", there.at("job/out")).expect("a link");
    let machines = there.machines(Times::default());
    let connection = ready(&machines);
    let session = connection.open_session_for(true, &[there.at("job")]).expect("a session");
    let mut source = session.source(|| false);
    assert!(source.open(&there.at("job/f")).is_ok());
    let path = there.at("job/out/s");
    let mut file = source.open(&path).expect("asked, at least");
    assert!(source.details(&path).is_err() && file.read(&mut [0; 9]).is_err());
    assert!(source.list(&there.at("job/out")).is_err() && source.remove(&path).is_err());
    assert!(there.has("secret/s"));
}

#[test]
fn an_edited_file_goes_back_where_it_came_from() {
    let there = Machine::new();
    let real = there.put("ed/real.txt", "v1");
    std::os::unix::fs::symlink("real.txt", there.at("ed/link.txt")).expect("a link");
    let machines = there.machines(Times::default());
    let connection = ready(&machines);
    let mut source = connection.open_session(false).source(|| false);
    let resolved = source.resolve(&there.at("ed/link.txt")).expect("a path");
    assert_eq!(resolved, real);
    let mut file = source.open(&resolved).expect("a file");
    let mut text = [0; 16];
    assert_eq!((file.read(&mut text), file.read(&mut text)), (Ok(2), Ok(0)));
    let opened = file.state().expect("an unchanged file");
    drop(file);

    let edited = there.put("here/real.txt", "v2");
    let upload = |opened, user: &mut User<'_>| {
        let sources = [edited.clone()];
        let shared = connection.share(&sources, false, None).expect("a session");
        let from_asker = Some(shared.session());
        let work = Work::Upload { over: resolved.clone(), opened, from_asker };
        connection.run(work, &sources, user)
    };
    let mut user = User::new(Choice::KeepBoth);
    let (made, result) = upload(opened, &mut user);
    assert_eq!((result, user.uploads.len()), (Ok(()), 0));
    assert_eq!(there.text("ed/real.txt"), "v2");
    assert!(made.uploaded.is_some_and(|now| now != opened));

    // It isn't what was opened any more: the user is asked.
    let (made, result) = upload(opened, &mut user);
    assert_eq!((result, user.uploads), (Ok(()), vec![false]));
    assert_eq!(made.names, ["real (1).txt"]);
}
