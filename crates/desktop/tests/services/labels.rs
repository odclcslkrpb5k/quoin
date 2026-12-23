//! `AppImage`s' names and icons, with a stand-in for the program that reads them.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use desktop::{AppFile, Folders, Label, Labels};

use crate::common::folder;

const PATIENCE: Duration = Duration::from_secs(10);

struct Desk(PathBuf);

impl Drop for Desk {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap_or_default();
    }
}

impl Desk {
    fn new() -> Self {
        let desk = Self(folder());
        desk.helper("cat \"$1\"");
        desk
    }

    /// The helper notes each run, and does `script`.
    fn helper(&self, script: &str) {
        let log = self.0.join("runs");
        let text = format!("#!/bin/sh\necho \"$2\" >> '{}'\n{script}\n", log.display());
        // Renamed: one that is being written can't be run.
        let new = self.0.join("new");
        std::fs::write(&new, text).expect("written");
        std::fs::set_permissions(&new, PermissionsExt::from_mode(0o755)).expect("ours");
        std::fs::rename(new, self.0.join("helper")).expect("renamed");
    }

    fn runs(&self) -> usize {
        std::fs::read_to_string(self.0.join("runs")).unwrap_or_default().lines().count()
    }

    /// One with this answer in it.
    fn app(&self, name: &str, answer: &[u8]) -> AppFile {
        let path = self.0.join(name);
        std::fs::write(&path, answer).expect("written");
        AppFile { path, mtime_ns: 5, size: 6 }
    }

    fn labels(&self, build: &str) -> (Labels, Receiver<Label>) {
        let home = Some(self.0.clone().into_os_string());
        let folders = Folders::from_environment(&|name| home.clone().filter(|_| name == "HOME"));
        let (tell, found) = channel();
        let tell = std::sync::Mutex::new(tell);
        let tell = move |label| base::lock(&tell).send(label).unwrap_or_default();
        let helper = self.0.join("helper");
        (Labels::new(&folders.expect("a home"), &helper, build, tell).expect("made"), found)
    }
}

/// Named "Tool", version 1.5, with a red icon of two pixels.
fn answer() -> Vec<u8> {
    let mut out = b"QUOIN-APPIMAGE 1\n\x04\0\0\0Tool\x03\0\0\x001.5\x02\0\0\0\x01\0\0\0".to_vec();
    out.extend([0xFFFF_0000_u32; 2].into_iter().flat_map(u32::to_ne_bytes));
    out
}

fn next(found: &Receiver<Label>) -> Label {
    found.recv_timeout(PATIENCE).expect("a label")
}

#[test]
fn an_answer_is_kept_until_the_file_changes() {
    let desk = Desk::new();
    let (labels, found) = desk.labels("one");
    let app = desk.app("tool.AppImage", &answer());
    labels.want(app.clone(), 2);
    let label = next(&found);
    assert_eq!((label.text.as_deref(), &label.file), (Some("Tool 1.5"), &app));
    assert_eq!(label.icon.expect("a picture").pixels, [0xFFFF_0000, 0xFFFF_0000, 0, 0]);
    let again = |file: &AppFile| {
        labels.want(file.clone(), 2);
        assert_eq!(next(&found).text.as_deref(), Some("Tool 1.5"));
        desk.runs()
    };
    assert_eq!(again(&app), 1);
    assert_eq!(again(&AppFile { mtime_ns: 6, ..app.clone() }), 2, "it changed");
    assert_eq!(again(&AppFile { mtime_ns: 6, size: 7, ..app.clone() }), 3);
    assert_eq!(again(&AppFile { mtime_ns: 6, size: 7, ..app.clone() }), 3);
    // Another Quoin may read more of it.
    let (other, found) = desk.labels("two");
    other.want(AppFile { mtime_ns: 6, size: 7, ..app }, 2);
    assert_eq!((next(&found).text.as_deref(), desk.runs()), (Some("Tool 1.5"), 4));
}

#[test]
fn what_cannot_be_read_is_not_tried_again() {
    let desk = Desk::new();
    let (labels, found) = desk.labels("one");
    let nothing = |label: Label| assert_eq!((label.text, label.icon), (None, None));
    let app = desk.app("bad.AppImage", b"no answer");
    for _ in 0..2 {
        labels.want(app.clone(), 2);
        nothing(next(&found));
    }
    assert_eq!(desk.runs(), 1);
    // But when nobody could say so, it is: no helper, one that was killed, a file that is locked.
    let app = desk.app("later.AppImage", &answer());
    std::fs::rename(desk.0.join("helper"), desk.0.join("away")).expect("renamed");
    labels.want(app.clone(), 2);
    nothing(next(&found));
    desk.helper("kill -9 $$");
    labels.want(app.clone(), 2);
    nothing(next(&found));
    desk.helper("cat \"$1\"");
    let access = |mode| {
        std::fs::set_permissions(&app.path, PermissionsExt::from_mode(mode)).expect("ours");
    };
    access(0);
    labels.want(app.clone(), 2);
    nothing(next(&found));
    access(0o600);
    labels.want(app.clone(), 2);
    assert_eq!(next(&found).text.as_deref(), Some("Tool 1.5"));
    // A right answer from a program that failed is none.
    desk.helper("cat \"$1\"; exit 1");
    labels.want(desk.app("worse.AppImage", &answer()), 2);
    nothing(next(&found));
    // What was kept is damaged: it is asked for again.
    desk.helper("cat \"$1\"");
    let app = desk.app("good.AppImage", &answer());
    labels.want(app.clone(), 2);
    next(&found);
    for file in std::fs::read_dir(desk.0.join(".cache/quoin/labels")).expect("kept").flatten() {
        let kept = std::fs::read(file.path()).expect("readable");
        let less = kept.get(..kept.len().saturating_sub(3)).expect("shorter");
        std::fs::write(file.path(), less).expect("written");
    }
    let before = desk.runs();
    labels.want(app, 2);
    assert_eq!((next(&found).text.as_deref(), desk.runs()), (Some("Tool 1.5"), before + 1));
}

#[test]
fn a_view_that_closes_stops_the_reading() {
    let desk = Desk::new();
    let mark = desk.0.join("mark");
    desk.helper(&format!("echo > '{0}.on'; sleep 1; echo > '{0}'", mark.display()));
    let (labels, found) = desk.labels("one");
    labels.want(desk.app("slow.AppImage", b""), 2);
    let started = Instant::now();
    while !Path::new(&format!("{}.on", mark.display())).exists() {
        assert!(started.elapsed() < PATIENCE, "it never ran");
        std::thread::sleep(Duration::from_millis(2));
    }
    drop(labels);
    assert!(found.recv_timeout(PATIENCE).is_err(), "nobody is told");
    std::thread::sleep(Duration::from_millis(1200));
    assert!(!mark.exists(), "it went on");
    let kept = std::fs::read_dir(desk.0.join(".cache/quoin/labels"));
    assert!(kept.is_err(), "that it was stopped says nothing of the file");
}
