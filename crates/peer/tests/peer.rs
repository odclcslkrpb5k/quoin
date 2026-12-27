//! What the server may see of the window's machine: only what was shared with it, by whatever name it
//! asks, and only while it is shared.

#![expect(clippy::expect_used, reason = "a test's own helpers may fail the test")]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base::{Kind, lock};
use fs::Source as _;
use peer::{Asker, Files, Outbox, Shared};
use proto::{Malformed, Message, decode, next_frame};

/// Made for a test, and deleted after it.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("quoin-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("a folder");
        Self(folder)
    }

    fn put(&self, path: &str, text: &str) {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().expect("in a folder")).expect("a folder");
        std::fs::write(path, text).expect("a file");
    }

    fn has(&self, path: &str) -> bool {
        self.0.join(path).symlink_metadata().is_ok()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.0));
    }
}

/// What the server can ask.
#[derive(Clone, Copy, Debug)]
enum Ask {
    List,
    Details,
    Read,
    Remove,
}

/// The window's side, and what it says.
struct Window {
    out: Arc<Outbox>,
    files: Arc<Files>,
    said: std::sync::Mutex<Vec<u8>>,
}

impl Window {
    fn new() -> Self {
        let out = Arc::new(Outbox::new().expect("an outbox"));
        let files = Arc::new(Files::new(Arc::clone(&out)));
        Self { out, files, said: std::sync::Mutex::default() }
    }

    fn share(&self, path: PathBuf, is_move: bool) -> Shared {
        self.files.share(&[path], is_move, None).expect("something that can be shared")
    }

    /// The first answer.
    fn ask(&self, ask: Ask, session: u64, path: &Path) -> Message {
        let path = path.to_owned();
        match ask {
            Ask::List => self.files.list(7, session, &path),
            Ask::Details => self.files.details(7, session, &path),
            Ask::Read => self.files.read(7, session, &path, 1 << 20).expect("a new channel"),
            Ask::Remove => self.files.remove(7, session, &path),
        }
        let started = Instant::now();
        let mut said = lock(&self.said);
        let mut first = None;
        loop {
            self.out
                .send(|bytes| {
                    said.extend_from_slice(bytes);
                    Ok(bytes.len())
                })
                .expect("it is kept");
            while let Some(frame) = next_frame(&said).expect("whole frames") {
                let size = frame.size;
                let message = decode(&frame).expect("a message");
                drop(said.drain(..size));
                // A file is read when its end is there; then the channel is free.
                let is_last = !matches!(message, Message::Data(_));
                let first = first.get_or_insert(message);
                if is_last {
                    return first.clone();
                }
            }
            assert!(started.elapsed() < Duration::from_secs(10), "no answer to {ask:?}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

#[test]
fn the_server_sees_only_what_is_shared() {
    let folder = Folder::new("shared");
    for path in ["job/f", "job/sub/g", "secret/s", "other", "jobber/x"] {
        folder.put(path, "text");
    }
    let link = |to: &Path, name: &str| {
        std::os::unix::fs::symlink(to, folder.0.join(name)).expect("a link");
    };
    link(&folder.0.join("secret"), "job/out");
    link(Path::new(".."), "job/up");

    let window = Window::new();
    let shared = window.share(folder.0.join("job"), false);
    let ask = |ask, name: &str| window.ask(ask, shared.session(), &folder.0.join(name));

    assert!(matches!(ask(Ask::List, "job"), Message::Listing { .. }));
    assert!(matches!(ask(Ask::Details, "job/sub/g"), Message::Stated(_)));
    assert_eq!(ask(Ask::Read, "job/f"), Message::Data(b"text".to_vec()));
    // A link in it is described, not followed.
    let Message::Stated(details) = ask(Ask::Details, "job/out") else {
        panic!("the link isn't described");
    };
    assert_eq!(details.target, Some(folder.0.join("secret").into_os_string()));

    for (what, name) in [
        (Ask::List, "."),
        (Ask::Details, "other"),
        (Ask::Read, "secret/s"),
        (Ask::List, "jobber"),
        (Ask::Read, "jobber/x"),
        (Ask::Read, "job/../other"),
        (Ask::Read, "job/./f"),
        (Ask::Read, "job//f"),
        (Ask::List, "job/out"),
        (Ask::Read, "job/out/s"),
        (Ask::Details, "job/out/s"),
        (Ask::List, "job/up"),
        (Ask::Read, "job/up/other"),
        (Ask::Details, "/"),
        (Ask::Remove, "job/f"),
    ] {
        let answer = ask(what, name);
        assert!(matches!(answer, Message::Failed(_)), "{what:?} {name}: {answer:?}");
    }
    let elsewhere = window.ask(Ask::List, shared.session() + 1, &folder.0.join("job"));
    assert!(matches!(elsewhere, Message::Failed(_)));
    assert!(folder.has("job/f"));

    let session = shared.session();
    drop(shared);
    let late = window.ask(Ask::List, session, &folder.0.join("job"));
    assert!(matches!(late, Message::Failed(_)));
}

#[test]
fn what_leads_out_cannot_be_deleted() {
    let folder = Folder::new("shared-move");
    folder.put("job/f", "text");
    folder.put("secret/s", "text");
    std::os::unix::fs::symlink(folder.0.join("secret"), folder.0.join("job/out")).expect("a link");
    let window = Window::new();
    let shared = window.share(folder.0.join("job"), true);
    let ask = |ask, name: &str| window.ask(ask, shared.session(), &folder.0.join(name));
    assert!(matches!(ask(Ask::List, "job"), Message::Listing { .. }));
    for name in ["job/out/s", "secret/s", "job/../secret/s"] {
        assert!(matches!(ask(Ask::Remove, name), Message::Failed(_)), "{name}");
    }
    assert!(folder.has("secret/s"));
}

#[test]
fn a_session_can_be_for_some_files_only() {
    let folder = Folder::new("narrow");
    for path in ["job/f", "two", "secret/s"] {
        folder.put(path, "text");
    }
    std::os::unix::fs::symlink(folder.0.join("secret"), folder.0.join("job/out")).expect("a link");
    let window = Window::new();
    let ask = |ask, name: &str| window.ask(ask, 9, &folder.0.join(name));
    window.files.open_session(9, true).expect("a new one");
    assert!(matches!(ask(Ask::Details, "job/out/s"), Message::Stated(_)), "everything, at first");
    window.files.close_session(9);
    window.files.open_session(9, true).expect("a new one");
    assert_eq!(window.files.narrow(9, vec![folder.0.join("job"), "/".into()]), Ok(()));
    assert_eq!(window.files.narrow(9, vec![folder.0.join("two")]), Ok(()));
    assert!(window.files.narrow(8, Vec::new()).is_err());
    assert_eq!(ask(Ask::Read, "job/f"), Message::Data(b"text".to_vec()));
    assert_eq!(ask(Ask::Read, "two"), Message::Data(b"text".to_vec()));
    for what in [Ask::List, Ask::Details, Ask::Read, Ask::Remove] {
        for name in ["job/out/s", "secret/s", "secret"] {
            assert!(matches!(ask(what, name), Message::Failed(_)), "{what:?} {name}");
        }
    }
    assert!(folder.has("secret/s"));
}

#[test]
fn what_nobody_takes_does_not_pile_up() {
    let folder = Folder::new("pile");
    folder.put("big", &"x".repeat(32 << 20));
    let window = Window::new();
    let shared = window.share(folder.0.join("big"), false);
    // The other side allows all of it at once, and then doesn't read.
    window.files.read(7, shared.session(), &folder.0.join("big"), u32::MAX).expect("a new channel");
    let mut most = 0;
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(500) {
        let look = |bytes: &[u8]| {
            most = bytes.len();
            Ok(0)
        };
        window.out.send(look).expect("nothing is taken");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!((1 << 20..5 << 20).contains(&most), "{most} bytes wait");
    window.files.cancel(7);
}

#[test]
fn more_of_a_file_than_was_allowed_is_refused() {
    let out = Arc::new(Outbox::new().expect("an outbox"));
    let asker = Arc::new(Asker::of_window(Arc::clone(&out)));
    let mut source = asker.open_session(false).source(|| false);
    let file = source.open(Path::new("/f")).expect("asked, at least");
    let mut said = Vec::new();
    let keep = |bytes: &[u8]| {
        said.extend_from_slice(bytes);
        Ok(bytes.len())
    };
    out.send(keep).expect("it is kept");
    let mut rest = said.as_slice();
    let mut channel = 0;
    while let Some(frame) = next_frame(rest).expect("whole frames") {
        channel = frame.channel;
        rest = rest.get(frame.size..).unwrap_or_default();
    }
    let send = || asker.take(channel, Message::Data(vec![0; 1 << 18]));
    for _ in 0..4 {
        assert_eq!(send(), Ok(None));
    }
    assert_eq!(send(), Err(Malformed));
    drop(file);
}

#[test]
fn a_move_deletes_only_what_it_listed() {
    let folder = Folder::new("shared-remove");
    folder.put("mv/keep", "1");
    folder.put("mv/go", "2");
    let window = Window::new();
    let shared = window.share(folder.0.join("mv"), true);
    let ask = |ask| window.ask(ask, shared.session(), &folder.0.join("mv"));
    assert!(matches!(ask(Ask::Details), Message::Stated(_)));
    assert!(matches!(ask(Ask::List), Message::Listing { .. }));
    folder.put("mv/new", "it came after the listing");
    std::thread::sleep(Duration::from_millis(20)); // for another time of change
    folder.put("mv/keep", "changed");
    assert!(matches!(ask(Ask::Remove), Message::Failed(_)));
    assert!(folder.has("mv/keep") && folder.has("mv/new") && !folder.has("mv/go"));
}

#[test]
fn not_everything_can_be_shared() {
    let window = Window::new();
    for path in ["/", "relative", "/a/../b", "/a//b", ""] {
        let shared = window.files.share(&[PathBuf::from(path)], false, None);
        assert_eq!(shared.map_err(|why| why.kind).err(), Some(Kind::InvalidArgument), "{path}");
    }
}

/// The next thing that is said, and to whom. None if nothing comes for a while.
fn next_said(window: &Window) -> Option<(u64, Message)> {
    let started = Instant::now();
    let mut said = lock(&window.said);
    while started.elapsed() < Duration::from_millis(500) {
        let keep = |bytes: &[u8]| {
            said.extend_from_slice(bytes);
            Ok(bytes.len())
        };
        window.out.send(keep).expect("it is kept");
        if let Some(frame) = next_frame(&said).expect("whole frames") {
            let (size, next) = (frame.size, (frame.channel, decode(&frame).expect("a message")));
            drop(said.drain(..size));
            return Some(next);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    None
}

fn is_busy(said: Option<&(u64, Message)>, asked: u64) -> bool {
    matches!(said, Some((channel, Message::Failed(why))) if *channel == asked && why.kind == Kind::Busy)
}

#[test]
fn only_so_much_is_done_at_once() {
    /// What files.rs allows.
    const AT_ONCE: u64 = 16;
    let folder = Folder::new("at-once");
    folder.put("f", "text");
    let path = folder.0.join("f");
    let window = Window::new();
    let shared = window.share(path.clone(), false);
    // Without leave to send anything, they wait.
    let read = |channel| window.files.read(channel, shared.session(), &path, 0);
    assert_eq!(read(0), Err(Malformed), "that is nobody's");
    for channel in 1..=AT_ONCE {
        assert_eq!(read(channel), Ok(()));
    }
    assert_eq!(read(1), Err(Malformed), "it is in use");
    assert_eq!(next_said(&window), None);
    window.files.details(100, shared.session(), &path);
    assert!(is_busy(next_said(&window).as_ref(), 100));

    // One that goes on makes room, and so does one that is cancelled, of which nothing is said.
    window.files.allow(1, 100);
    assert_eq!(next_said(&window), Some((1, Message::Data(b"text".to_vec()))));
    assert!(matches!(next_said(&window), Some((1, Message::End { has_changed: false, .. }))));
    window.files.cancel(2);
    assert_eq!(next_said(&window), None);
    for channel in [1, 2] {
        assert_eq!(read(channel), Ok(()));
    }
    assert_eq!(next_said(&window), None, "there was room for both");

    // Once the other side is gone, all of them end, and nothing begins.
    window.files.end();
    assert_eq!(next_said(&window), None);
    window.files.details(101, shared.session(), &path);
    assert!(is_busy(next_said(&window).as_ref(), 101));
}

/// All that was said so far, and to whom.
fn all_said(out: &Outbox) -> Vec<(u64, Message)> {
    let mut said = Vec::new();
    let keep = |bytes: &[u8]| {
        said.extend_from_slice(bytes);
        Ok(bytes.len())
    };
    out.send(keep).expect("it is kept");
    let mut rest = said.as_slice();
    let mut messages = Vec::new();
    while let Some(frame) = next_frame(rest).expect("whole frames") {
        messages.push((frame.channel, decode(&frame).expect("a message")));
        rest = rest.get(frame.size..).unwrap_or_default();
    }
    messages
}

#[test]
fn what_is_no_longer_wanted_is_called_off() {
    let out = Arc::new(Outbox::new().expect("an outbox"));
    let asker = Arc::new(Asker::of_window(Arc::clone(&out)));
    let session = asker.open_session(false);
    let mut source = session.source(|| false);
    let open = |source: &mut peer::Asked| {
        let file = source.open(Path::new("/f")).expect("asked, at least");
        let said = all_said(&out);
        let read = said.iter().find(|(_, message)| matches!(message, Message::Read { .. }));
        (file, read.expect("the question").0)
    };

    // One that is given up says so.
    let (file, channel) = open(&mut source);
    drop(file);
    assert_eq!(all_said(&out), [(channel, Message::Cancel)]);
    let late = Message::Data(vec![0]);
    assert_eq!(asker.take(channel, late.clone()), Ok(Some(late)), "nobody waits for it");

    // One that was read to its end doesn't.
    let (mut file, channel) = open(&mut source);
    let end = Message::End { has_changed: false, was_read: base::Token::default() };
    for message in [Message::Data(b"text".to_vec()), end] {
        assert_eq!(asker.take(channel, message), Ok(None));
    }
    let mut buffer = [0; 16];
    assert_eq!(file.read(&mut buffer), Ok(4));
    assert_eq!(file.read(&mut buffer), Ok(0));
    assert!(file.state().is_some());
    drop(file);
    assert_eq!(all_said(&out), []);

    // The session ends with the last who uses it.
    drop(session);
    assert_eq!(all_said(&out), []);
    drop(source);
    assert!(matches!(all_said(&out).as_slice(), [(_, Message::Forget)]));
}

#[test]
fn whoever_reads_asks_for_more_in_time() {
    /// What asker.rs lets the other side send ahead, and the most that a message holds.
    const AHEAD: usize = 1 << 20;
    const PIECE: usize = 1 << 16;
    let out = Arc::new(Outbox::new().expect("an outbox"));
    let asker = Arc::new(Asker::of_window(Arc::clone(&out)));
    let mut source = asker.open_session(false).source(|| false);
    let mut file = source.open(Path::new("/f")).expect("asked, at least");
    let channel = all_said(&out).last().expect("the question").0;
    let mut buffer = vec![0; PIECE];
    let mut said = Vec::new();
    for _ in 0..AHEAD / PIECE {
        assert_eq!(asker.take(channel, Message::Data(vec![0; PIECE])), Ok(None));
        assert_eq!(file.read(&mut buffer), Ok(PIECE));
        said.extend(all_said(&out));
    }
    let half = Message::Credit(u32::try_from(AHEAD / 2).expect("it is small"));
    assert_eq!(said, [(channel, half.clone()), (channel, half)]);
}

#[test]
fn nothing_is_lost_or_kept_however_it_is_sent() {
    let out = Outbox::new().expect("an outbox");
    let all: Vec<u8> = (0..=255).cycle().take(5 << 20).collect();
    out.put_bytes(&all);
    let mut sent = Vec::new();
    // Pieces of odd sizes, some of them larger than what is taken out at once.
    for size in [1, 70_001, 1_500_003].into_iter().cycle() {
        if out.is_empty() {
            break;
        }
        let take = |bytes: &[u8]| {
            let piece = bytes.get(..size).unwrap_or(bytes);
            sent.extend_from_slice(piece);
            Ok(piece.len())
        };
        out.send(take).expect("it is taken");
    }
    assert!(sent == all, "it isn't the same");

    // With much waiting, a list waits, until there is room, nobody wants it, or all is over.
    let message = Message::Listing { entries: Vec::new(), is_last: true };
    let waits = |is_wanted: bool, end: &dyn Fn()| {
        out.put_bytes(&all);
        std::thread::scope(|scope| {
            let waiting = scope.spawn(|| out.answer_in_turn(1, &message, || is_wanted));
            std::thread::sleep(Duration::from_millis(50));
            assert_eq!(waiting.is_finished(), !is_wanted);
            end();
        });
        let mut left = Vec::new();
        let keep = |bytes: &[u8]| {
            left.extend_from_slice(bytes);
            Ok(bytes.len())
        };
        out.send(keep).expect("it is kept");
        left.len()
    };
    assert_eq!(waits(false, &|| ()), all.len(), "it isn't said");
    let room = || out.send(|bytes| Ok(bytes.len())).expect("it is taken");
    assert!((1..100).contains(&waits(true, &room)), "it is said alone");
    // The list itself may still be put there, for nobody.
    assert!(waits(true, &|| out.close()) < 100, "what waited is dropped");
}
