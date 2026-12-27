//! Folders as a window follows them, here and on another machine.

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use base::{GitState, Kind, Scan};
use client::{FolderNews, LiveFolder};
use logic::Place;

use crate::common::{Desk, PATIENCE};

fn look(desk: &Desk, place: &Place) -> (LiveFolder, Receiver<FolderNews>) {
    let (tell, news) = channel();
    let folder = LiveFolder::open(&desk.tools.machines, place, move |news| drop(tell.send(news)));
    (folder.expect("it can be watched"), news)
}

fn hear(news: &Receiver<FolderNews>, mut is_it: impl FnMut(&FolderNews) -> bool) {
    while !is_it(&news.recv_timeout(PATIENCE).expect("news of it")) {}
}

/// Waits for a whole listing.
fn listing(news: &Receiver<FolderNews>) -> Vec<OsString> {
    let mut names = Vec::new();
    hear(news, |news| {
        let FolderNews::Scan(Scan::Chunk { is_last, entries, .. }) = news else { return false };
        names.extend(entries.iter().map(|entry| entry.name.clone()));
        *is_last
    });
    names.sort();
    names
}

fn has_new(name: &str) -> impl FnMut(&FolderNews) -> bool {
    move |news| {
        matches!(news, FolderNews::Scan(Scan::Change { entries, .. })
            if entries.iter().any(|entry| entry.name == name))
    }
}

#[test]
fn a_folder_is_followed_here_and_there() {
    let desk = Desk::new();
    desk.machine.put("f/a", "");
    for (place, new) in [(desk.here("f"), "b"), (desk.there("f"), "c")] {
        let (folder, news) = look(&desk, &place);
        assert!(listing(&news).contains(&"a".into()));
        desk.machine.put(&format!("f/{new}"), "");
        hear(&news, has_new(new));
        drop(folder);
        std::thread::sleep(Duration::from_millis(100));
        desk.machine.put("f/late", "");
        std::thread::sleep(Duration::from_millis(100));
        assert!(!news.try_iter().any(|news| has_new("late")(&news)));
        std::fs::remove_file(desk.machine.at("f/late")).expect("it was there");
    }
    let (_folder, news) = look(&desk, &desk.there("nowhere"));
    hear(&news, |news| matches!(news, FolderNews::Scan(Scan::Failed(_))));
}

#[test]
fn everything_is_closed_before_sleep() {
    let desk = Desk::new();
    desk.machine.put("f/a", "");
    let (folder, news) = look(&desk, &desk.there("f"));
    assert_eq!(listing(&news), ["a"]);
    desk.tools.machines.close_all();
    hear(&news, |news| matches!(news, FolderNews::Lost(ended) if ended.error.kind == Kind::Closed));
    // As when there is a network again.
    folder.retry();
    assert_eq!(listing(&news), ["a"]);
}

#[test]
fn a_lost_folder_comes_back() {
    let desk = Desk::new();
    desk.machine.put("f/a", "");
    let (folder, news) = look(&desk, &desk.there("f"));
    assert_eq!(listing(&news), ["a"]);
    desk.machine.put("mode", "deny");
    desk.machine.signal("-KILL");
    let is_lost = |news: &FolderNews| matches!(news, FolderNews::Lost(_));
    hear(&news, is_lost);
    // Again after a second, and in vain.
    let needs_login =
        |news: &FolderNews| matches!(news, FolderNews::Lost(ended) if ended.needs_login);
    hear(&news, needs_login);
    desk.machine.put("f/b", "");
    std::fs::remove_file(desk.machine.at("mode")).expect("it was there");
    let started = Instant::now();
    folder.retry();
    assert_eq!(listing(&news), ["a", "b"]);
    assert!(started.elapsed() < Duration::from_millis(1500), "it didn't wait");
    // By itself, too: after two seconds, as the first try is in vain.
    desk.machine.put("mode", "deny");
    desk.machine.signal("-KILL");
    hear(&news, needs_login);
    std::fs::remove_file(desk.machine.at("mode")).expect("it was there");
    assert_eq!(listing(&news), ["a", "b"]);
    // It was there again, so the next wait is a short one, not four seconds.
    let started = Instant::now();
    desk.machine.signal("-KILL");
    hear(&news, is_lost);
    assert_eq!(listing(&news), ["a", "b"]);
    assert!(started.elapsed() < Duration::from_millis(2500), "it waited longer and longer");
}

#[test]
fn git_is_heard_here_and_there() {
    let desk = Desk::new();
    let file = desk.machine.put("repo/new.txt", "");
    let git = |arguments: &[&str]| {
        let mut git = Command::new("git");
        git.current_dir(file.parent().expect("a folder")).args(arguments);
        git.env("HOME", Path::new("/nonexistent")).env("GIT_CONFIG_NOSYSTEM", "1");
        assert!(git.status().expect("git runs").success());
    };
    git(&["init", "-q"]);
    for place in [desk.here("repo"), desk.there("repo")] {
        let (_folder, news) = look(&desk, &place);
        hear(&news, |news| {
            matches!(news, FolderNews::Git(Some(git))
                if git.names.contains(&("new.txt".into(), GitState::Untracked)))
        });
    }
}

/// What git says of very many files comes in parts, and is told as one.
#[test]
fn git_is_heard_of_more_files_than_one_message_holds() {
    /// Names of 200 bytes, so that they take three messages.
    const FILES: usize = 2 * proto::FRAME_MAX / 200 + 1000;
    let desk = Desk::new();
    let folder = desk.machine.folder("many");
    for number in 0..FILES {
        std::fs::write(folder.join(format!("{number:0>200}")), "").expect("a file");
    }
    let mut git = Command::new("git");
    git.current_dir(&folder).args(["init", "-q"]);
    git.env("HOME", Path::new("/nonexistent")).env("GIT_CONFIG_NOSYSTEM", "1");
    assert!(git.status().expect("git runs").success());
    let (_folder, news) = look(&desk, &desk.there("many"));
    let mut count = 0;
    hear(&news, |news| {
        let FolderNews::Git(Some(git)) = news else { return false };
        count = git.names.iter().filter(|(_, state)| *state == GitState::Untracked).count();
        true
    });
    assert_eq!(count, FILES, "the first that is told is all of it");
}
