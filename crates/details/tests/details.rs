//! What Properties says.
#![expect(clippy::expect_used, reason = "a failure here is a failed test")]

use std::path::Path;

use base::{GitCommit, GitFile, GitState, Info};
use details::{Class, Permissions, Right, Section, general, size_text};
use logic::Place;

fn file() -> Info {
    Info {
        mode: 0o100_640,
        size: 1_572_864,
        uid: 1000,
        gid: 7,
        owner: Some("me".to_owned()),
        mtime_ns: -1,
        ..Info::default()
    }
}

fn folder_of_root() -> Info {
    Info { mode: 0o040_755, ..file() }
}

fn lines(section: &Section) -> Vec<String> {
    let line = |field: &details::Field| {
        format!("{}: {}", field.label, field.value.shown(&|seconds| Some(format!("@{seconds}"))))
    };
    section.fields.iter().map(line).collect()
}

fn at(path: &str) -> Place {
    Place::here(Path::new(path)).expect("a path")
}

#[test]
fn a_file_is_described() {
    let mut info = file();
    info.btime_ns = Some(5_999_999_999);
    info.git = Some(GitFile::Known {
        state: GitState::Added,
        branch: "main".to_owned(),
        commit: Some(GitCommit {
            hash: "1a2b".to_owned(),
            author: "A".to_owned(),
            time: 9,
            subject: "S\u{202e}".to_owned(),
        }),
    });
    let shown = lines(&general(&at("/a/b.png"), "image/png", &info));
    assert_eq!(
        shown[..10],
        [
            "Name: b.png",
            "Location: /a",
            "Type: image/png",
            "Size: 1.5 MiB (1572864 bytes)",
            // Before 1970, and never rounded to the second after.
            "Modified: @-1",
            "Accessed: @0",
            "Changed: @0",
            "Created: @5",
            "Owner: me (1000)",
            "Group: 7",
        ]
    );
    assert_eq!(shown[10..12], ["Git: New, staged", "Branch: main"]);
    assert!(shown[12].starts_with("Last commit: 1a2b · @9 · A · S"), "{}", shown[12]);
    info.git = Some(GitFile::Failed("git took too long".to_owned()));
    let section = general(&at("/a/b.png"), "image/png", &info);
    assert_eq!(lines(&section).last().map(String::as_str), Some("Git: git took too long"));
    assert!(section.get("Branch").is_none());
}

#[test]
fn folders_and_links_are_what_they_are() {
    let folder = Info { mode: 0o040_755, ..file() };
    let section = general(&at("/a"), "inode/directory", &folder);
    assert_eq!(lines(&section)[..3], ["Name: a", "Location: /", "Type: Folder"]);
    assert!(section.get("Size").is_none());
    let link = Info { link: Some("no/where".into()), dangling: true, ..folder };
    let section = general(&at("/a"), "inode/symlink", &link);
    assert_eq!(lines(&section)[2..4], ["Type: Broken link", "Link target: no/where"]);
    let root = general(&at("/"), "inode/directory", &folder_of_root());
    assert_eq!(lines(&root)[..2], ["Name: /", "Location: /"]);
}

#[test]
fn permissions_are_changed_by_whom_they_let() {
    let mut mine = Permissions::of(&file(), Some(1000));
    assert_eq!((mine.octal().as_str(), mine.is_changed()), ("640", false));
    assert!(mine.has(Class::Group, Right::Read) && !mine.has(Class::Group, Right::Write));
    mine.set(Class::Others, Right::Execute, true);
    mine.set(Class::Owner, Right::Write, false);
    assert_eq!((mine.octal().as_str(), mine.bits(), mine.is_changed()), ("441", 0o441, true));
    mine.set(Class::Others, Right::Execute, false);
    mine.set(Class::Owner, Right::Write, true);
    assert!(!mine.is_changed(), "it is as it was");
    assert_eq!(Permissions::of(&file(), Some(0)).locked, None, "root may");
    for me in [Some(1001), None] {
        let locked = Permissions::of(&file(), me).locked;
        assert_eq!(locked.as_deref(), Some("Only me (1000) can change these."));
    }
    let broken = Permissions::of(&Info { dangling: true, ..file() }, Some(1000));
    assert_eq!(broken.locked.as_deref(), Some("A broken link has no permissions."));
}

#[test]
fn sizes_are_written_as_glib_writes_them() {
    for (bytes, wanted) in [
        (0, "0 bytes"),
        (1, "1 byte"),
        (1023, "1023 bytes"),
        (1024, "1.0 KiB"),
        (1024 * 1024 - 1, "1024.0 KiB"),
        (1_300_000, "1.2 MiB"),
        (5 << 30, "5.0 GiB"),
        (u64::MAX, "16.0 EiB"),
    ] {
        assert_eq!(size_text(bytes), wanted, "{bytes}");
    }
}
