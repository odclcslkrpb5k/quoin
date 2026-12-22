//! What is in the trash already is never lost to what comes after it.

#![expect(clippy::expect_used, clippy::panic, reason = "a test's own helpers may fail the test")]

use std::fs as disk;
use std::path::{Path, PathBuf};

use base::{Choice, Error};
use fs::{Answer, Home, Hooks, Job, Local, Settings, Trial};

/// Nothing should be asked.
struct Silent;

impl Hooks for Silent {
    fn conflict(&mut self, from: &Path, _: &Path, _: bool) -> (Choice, bool) {
        panic!("asked about {}", from.display())
    }
    fn error(&mut self, path: &Path, error: &Error) -> Answer {
        panic!("{}: {error}", path.display())
    }
    fn untrashable(&mut self, path: &Path) -> bool {
        panic!("no trash for {}", path.display())
    }
    fn progress(&mut self, _: u64, _: u64, _: &Path) {}
    fn is_cancelled(&mut self) -> bool {
        false
    }
    fn upload_conflict(&mut self, _: &Path, _: bool) -> Choice {
        Choice::Cancel
    }
}

fn write(path: &Path, text: &str) {
    disk::create_dir_all(path.parent().expect("in a folder")).expect("a folder");
    disk::write(path, text).expect("a file");
}

fn trashing_twice(plain_rename: bool) {
    let mark = format!("quoin-trash-{}-{plain_rename}", std::process::id());
    let root: PathBuf = std::env::temp_dir().join(mark);
    let (file, data) = (root.join("a.txt"), root.join("data"));
    // Left by somebody without a note: GLib's own trash replaces it.
    write(&data.join("Trash/files/a.txt"), "orphan");
    let settings = Settings {
        home: Home { folder: root.clone(), data: data.clone() },
        trial: Trial { plain_rename, ..Trial::default() },
    };
    for text in ["first", "second"] {
        write(&file, text);
        let sources = [file.clone()];
        let outcome = fs::run(&mut Local, Job::Trash, &sources, &mut Silent, &settings);
        assert_eq!(outcome.result, Ok(()));
        assert!(!file.exists());
    }
    let trash = |name: &str| disk::read_to_string(data.join("Trash").join(name)).expect(name);
    assert_eq!(trash("files/a.txt"), "orphan");
    assert_eq!(trash("files/a.2.txt"), "first");
    assert_eq!(trash("files/a.3.txt"), "second");
    assert!(trash("info/a.2.txt.trashinfo").contains(&format!("\nPath={}\n", file.display())));
    let notes = disk::read_dir(data.join("Trash/info")).expect("the notes").count();
    assert_eq!(notes, 2, "one for each, and no leftovers");
    disk::remove_dir_all(&root).expect("cleaned up");
}

#[test]
fn nothing_in_the_trash_is_replaced() {
    trashing_twice(false);
}

#[test]
fn nor_where_renaming_can_only_replace() {
    trashing_twice(true);
}
