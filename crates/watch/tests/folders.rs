//! Watching real folders.

#![expect(clippy::expect_used, clippy::panic, reason = "a test's own helpers may fail the test")]

mod common;

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::Path;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Weak};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use base::{Entry, EntryKind, Scan};
use common::Folder;
use watch::{FolderWatch, Limits, watch_folder, watch_folder_within};

/// How long something may take before the test fails.
const PATIENCE: Duration = Duration::from_secs(20);
/// Names that the storm plays with.
const STORM_NAMES: u64 = 500;

/// What a window would show.
struct Shown {
    messages: Receiver<Scan>,
    /// `None` once the watch was dropped.
    watch: Option<FolderWatch>,
    entries: HashMap<OsString, Entry>,
    is_whole: bool,
    is_live: bool,
    free: Option<u64>,
    snapshots: u32,
    end: Option<Scan>,
}

impl Shown {
    fn of(folder: &Path, limits: Limits) -> Self {
        let (tell, messages) = channel();
        let watch = watch_folder_within(folder, limits, move |scan| drop(tell.send(scan)));
        Self {
            messages,
            watch: Some(watch.expect("a watch")),
            entries: HashMap::new(),
            is_whole: false,
            is_live: false,
            free: None,
            snapshots: 0,
            end: None,
        }
    }

    /// Opened, and all there.
    fn ready(folder: &Path) -> Self {
        let mut shown = Self::of(folder, Limits::default());
        shown.until("a whole listing", |shown| shown.is_whole);
        assert!(shown.is_live);
        shown
    }

    fn take(&mut self, scan: Scan) {
        assert_eq!(self.end, None, "nothing comes after the end");
        match scan {
            Scan::Chunk { is_first, is_last, is_live, free, entries } => {
                if is_first {
                    self.entries.clear();
                    self.snapshots = self.snapshots.saturating_add(1);
                }
                self.entries.extend(entries.into_iter().map(|entry| (entry.name.clone(), entry)));
                (self.is_whole, self.is_live) = (is_last, is_live);
                self.free = free;
            }
            Scan::Change { removed, entries, .. } => {
                assert!(self.is_whole, "a change in the middle of a listing");
                assert!(!removed.is_empty() || !entries.is_empty(), "a change of nothing");
                for name in removed {
                    self.entries.remove(&name);
                }
                self.entries.extend(entries.into_iter().map(|entry| (entry.name.clone(), entry)));
            }
            end @ (Scan::Failed(_) | Scan::Gone) => self.end = Some(end),
        }
    }

    fn until(&mut self, what: &str, is_so: impl Fn(&Self) -> bool) {
        let end = Instant::now().checked_add(PATIENCE).expect("a time");
        while !is_so(self) {
            let left = end.saturating_duration_since(Instant::now());
            match self.messages.recv_timeout(left) {
                Ok(scan) => self.take(scan),
                Err(why) => {
                    panic!("{why}, waiting for {what}: {:?} {:?}", self.end, self.entries)
                }
            }
        }
    }

    /// Until it shows exactly what is in `folder`.
    fn until_right(&mut self, folder: &Path) {
        self.until("what is there", |shown| {
            let there = fs::read_dir(folder).expect("a folder").map(|entry| entry.expect("read"));
            let there: Vec<OsString> = there.map(|entry| entry.file_name()).collect();
            shown.is_whole
                && there.len() == shown.entries.len()
                && there.iter().all(|name| shown.entries.contains_key(name))
        });
    }

    fn entry(&self, name: &str) -> &Entry {
        self.entries.get(OsStr::new(name)).expect("an entry")
    }
}

#[test]
fn a_listing_says_what_each_is() {
    let folder = Folder::new("listing");
    folder.put("a.txt", "12345");
    folder.put("sub/x", "");
    let program = folder.put("program", "#!");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    symlink("sub", folder.join("to-sub")).unwrap();
    symlink("nowhere", folder.join("broken")).unwrap();
    let _socket = std::os::unix::net::UnixListener::bind(folder.join("socket")).unwrap();
    let odd = OsStr::from_bytes(b"bad\xff\xfename");
    folder.put(odd, "");
    let shown = Shown::ready(&folder.0);
    assert_eq!(shown.entries.len(), 7);
    assert!(shown.free.unwrap() > 0);
    let file = shown.entry("a.txt");
    assert_eq!((file.kind, file.size, file.is_executable), (EntryKind::File, 5, false));
    let there = fs::metadata(folder.join("a.txt")).unwrap();
    assert_eq!(file.mtime_ns, there.mtime() * 1_000_000_000 + there.mtime_nsec());
    assert!(shown.entry("program").is_executable);
    let sub = shown.entry("sub");
    assert_eq!((sub.kind, sub.is_link, sub.is_executable), (EntryKind::Folder, false, false));
    let link = shown.entry("to-sub");
    assert_eq!((link.kind, link.is_link), (EntryKind::Folder, true));
    let broken = shown.entry("broken");
    assert_eq!((broken.kind, broken.is_link), (EntryKind::BrokenLink, true));
    assert!(broken.mtime_ns > 0, "the link's own time");
    assert_eq!(shown.entry("socket").kind, EntryKind::Socket);
    assert!(shown.entries.contains_key(odd));
}

#[test]
fn changes_are_told_as_they_happen() {
    let folder = Folder::new("changes");
    let first = folder.put("first", "1");
    let mut shown = Shown::ready(&folder.0);
    folder.put("created", "");
    shown.until_right(&folder.0);
    let time = UNIX_EPOCH + Duration::from_secs(1000);
    fs::File::options().write(true).open(&first).unwrap().set_modified(time).unwrap();
    shown.until("the new time", |shown| shown.entry("first").mtime_ns == 1_000_000_000_000);
    fs::rename(&first, folder.join("renamed")).unwrap();
    shown.until_right(&folder.0);
    fs::remove_file(folder.join("created")).unwrap();
    fs::create_dir(folder.join("new folder")).unwrap();
    shown.until_right(&folder.0);
    assert_eq!(shown.entry("new folder").kind, EntryKind::Folder);
    assert_eq!(shown.snapshots, 1, "no need to read it all again");
}

#[test]
fn many_come_in_chunks_and_the_first_is_small() {
    let folder = Folder::new("many");
    for n in 0..20_000 {
        folder.put(format!("f{n:05}"), "");
    }
    let (tell, messages) = channel();
    let _watch = watch_folder(&folder.0, move |scan| drop(tell.send(scan))).unwrap();
    let mut sizes = Vec::new();
    loop {
        let Scan::Chunk { is_first, is_last, free, entries, .. } =
            messages.recv_timeout(PATIENCE).unwrap()
        else {
            panic!("not a chunk")
        };
        assert_eq!(is_first, sizes.is_empty());
        assert_eq!(free.is_some(), is_last);
        sizes.push(entries.len());
        if is_last {
            break;
        }
    }
    assert_eq!(sizes, [256, 8192, 8192, 3360]);
}

/// Small random numbers, the same each time.
fn next(seed: &mut u64) -> u64 {
    *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
    *seed >> 33
}

/// Thousands of changes in a row, and in the end it shows what is there.
fn storm(name: &str, limits: Limits) -> Shown {
    let folder = Folder::new(name);
    let mut shown = Shown::of(&folder.0, limits);
    shown.until("a whole listing", |shown| shown.is_whole);
    let path = folder.0.clone();
    let blower = thread::spawn(move || {
        let mut seed = 777;
        for _ in 0..30_000 {
            let mut any = || path.join(format!("n{}", next(&mut seed) % STORM_NAMES));
            let (one, other) = (any(), any());
            match next(&mut seed) % 4 {
                0 => drop(fs::write(&one, "")),
                1 => drop(fs::remove_file(&one)),
                2 => drop(fs::rename(&one, &other)),
                _ => drop(fs::create_dir(&one).and_then(|()| fs::remove_dir(&one))),
            }
        }
    });
    blower.join().expect("a storm");
    shown.until_right(&folder.0);
    shown
}

#[test]
fn a_storm_is_followed() {
    storm("storm", Limits::default());
}

#[test]
fn a_storm_of_too_many_names_is_followed_by_reading_again() {
    let shown = storm("storm-names", Limits { names: 8, ..Limits::default() });
    assert!(shown.snapshots > 1);
}

#[test]
fn a_storm_of_lost_events_is_followed_by_reading_again() {
    let shown = storm("storm-events", Limits { events: 0, ..Limits::default() });
    assert!(shown.snapshots > 1);
}

/// `leave` takes away `folder`, which is `parts` below a folder of its own.
fn goes(name: &str, parts: &str, limits: Limits, leave: impl Fn(&Folder, &Path)) {
    let outer = Folder::new(name);
    let folder = outer.join(parts);
    fs::create_dir_all(&folder).expect("a folder");
    let mut shown = Shown::of(&folder, limits);
    shown.until("a whole listing", |shown| shown.is_whole);
    leave(&outer, &folder);
    shown.until("the end", |shown| shown.end.is_some());
    assert_eq!(shown.end, Some(Scan::Gone));
}

#[test]
fn a_deleted_folder_is_gone() {
    // The scanner has it open, so the folder's own watch says nothing.
    goes("rmdir", "held", Limits::default(), |_, folder| fs::remove_dir(folder).unwrap());
}

#[test]
fn a_folder_deleted_with_all_around_it_is_gone() {
    goes("nested", "a/b", Limits::default(), |outer, _| {
        fs::remove_dir_all(outer.join("a")).unwrap();
    });
}

#[test]
fn a_moved_folder_is_gone() {
    goes("moved", "here", Limits::default(), |outer, folder| {
        fs::rename(folder, outer.join("there")).unwrap();
    });
}

#[test]
fn a_folder_replaced_by_another_is_gone() {
    goes("replaced", "here", Limits::default(), |outer, folder| {
        fs::create_dir(outer.join("other")).unwrap();
        fs::rename(outer.join("other"), folder).unwrap();
    });
}

#[test]
fn a_deletion_among_lost_events_is_noticed() {
    let limits = Limits { events: 0, ..Limits::default() };
    goes("lost", "here", limits, |_, folder| fs::remove_dir(folder).unwrap());
}

#[test]
fn what_happens_beside_it_is_no_concern() {
    let outer = Folder::new("beside");
    let (folder, other) = (outer.join("me"), outer.join("me2"));
    fs::create_dir(&folder).unwrap();
    fs::create_dir(&other).unwrap();
    let mut shown = Shown::ready(&folder);
    fs::remove_dir(&other).unwrap();
    outer.put("me/still here", "");
    shown.until_right(&folder);
    assert_eq!(shown.end, None);
}

#[test]
fn what_cannot_be_listed_says_why() {
    let folder = Folder::new("refused");
    let file = folder.put("file", "");
    let locked = folder.join("locked");
    fs::create_dir(&locked).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o0)).unwrap();
    // ENOENT, ENOTDIR and EACCES.
    for (path, errno) in [(folder.join("none"), 2), (file, 20), (locked, 13)] {
        let mut shown = Shown::of(&path, Limits::default());
        shown.until("an error", |shown| shown.end.is_some());
        assert_eq!(shown.end, Some(Scan::Failed(errno)));
    }
}

fn inotify_instances() -> usize {
    let all = fs::read_dir("/proc/self/fd").expect("open files");
    let targets = all.filter_map(|fd| fs::read_link(fd.ok()?.path()).ok());
    targets.filter(|target| target.as_os_str() == "anon_inode:inotify").count()
}

#[test]
fn all_folders_share_one_instance_and_one_watch_each() {
    let outer = Folder::new("shared");
    let folders: Vec<_> = (0..10).map(|n| outer.join(format!("d{n}"))).collect();
    for folder in &folders {
        fs::create_dir(folder).unwrap();
    }
    let mut all: Vec<Shown> = folders.iter().map(|folder| Shown::ready(folder)).collect();
    assert_eq!(inotify_instances(), 1);
    // Another look at one of them, and it stays when the first one leaves.
    let mut again = Shown::ready(&folders[0]);
    let first = all.remove(0);
    drop(first.watch);
    // Its thread has ended once nobody can tell anything any more.
    while first.messages.recv_timeout(PATIENCE).is_ok() {}
    outer.put("d0/one", "");
    again.until_right(&folders[0]);
    // The folder that they are all in is watched for each of them, and now for itself.
    let mut parent = Shown::ready(&outer.0);
    fs::remove_dir(&folders[1]).unwrap();
    parent.until_right(&outer.0);
    all[0].until("the end", |shown| shown.end.is_some());
    outer.put("after", "");
    parent.until_right(&outer.0);
}

/// What the function that is told holds is released when its thread ends.
fn has_ended(held: &Weak<()>) -> bool {
    let end = Instant::now().checked_add(PATIENCE).expect("a time");
    while held.strong_count() > 0 && Instant::now() < end {
        thread::sleep(Duration::from_millis(1));
    }
    held.strong_count() == 0
}

#[test]
fn dropped_watches_end_wherever_they_are() {
    let folder = Folder::new("dropped");
    for n in 0..5000 {
        folder.put(format!("f{n}"), "");
    }
    let held = Arc::new(());
    for round in 0..50 {
        let (tell, messages) = channel();
        let held = Arc::clone(&held);
        let watch = watch_folder(&folder.0, move |scan| {
            assert!(Arc::strong_count(&held) > 0);
            drop(tell.send(scan));
        });
        // Before, during and after the listing.
        for _ in 0..round % 5 {
            drop(messages.recv_timeout(Duration::from_millis(5)));
        }
        drop(watch.unwrap());
    }
    let weak = Arc::downgrade(&held);
    drop(held);
    assert!(has_ended(&weak));
}
