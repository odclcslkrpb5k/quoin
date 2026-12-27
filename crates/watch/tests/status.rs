//! What git prints, read strictly. The C version's cases; tests/golden/git.txt has many more.

#![expect(clippy::expect_used, reason = "a test's own helpers may fail the test")]

use std::ffi::OsStr;

use base::{GitState, Kind};
use proptest::prelude::*;
use watch::git::Status;

const MIXED: [&str; 14] = [
    "# branch.oid 1234567890abcdef1234567890abcdef12345678",
    "# branch.head main",
    "# branch.upstream origin/main",
    "# branch.ab +2 -1",
    "1 .M N... 100644 100644 100644 aaaa bbbb src/a.c",
    "1 M. N... 100644 100644 100644 aaaa bbbb src/b.c",
    "1 MM N... 100644 100644 100644 aaaa bbbb c.txt",
    "1 A. N... 000000 100644 100644 0000 bbbb new file.txt",
    "2 R. N... 100644 100644 100644 aaaa bbbb R100 docs/new name.md\0docs/old.md",
    "u UU N... 100644 100644 100644 100644 aaaa bbbb cccc deep/x/conflict.c",
    "? untracked/",
    "? loose.txt",
    "! build/",
    "! src/a.o",
];

fn output(records: &[&str]) -> Vec<u8> {
    records.iter().flat_map(|record| [record.as_bytes(), b"\0"].concat()).collect()
}

/// The names in a folder with their states, and the others' state.
fn in_folder(status: &Status<'_>, folder: &str) -> (Vec<(String, GitState)>, GitState) {
    let (names, others) = status.in_folder(OsStr::new(folder));
    let names = names.into_iter().map(|(name, state)| (name.into_string().expect("text"), state));
    (names.collect(), others)
}

fn named(names: &[(&str, GitState)]) -> Vec<(String, GitState)> {
    names.iter().map(|&(name, state)| (name.to_owned(), state)).collect()
}

#[test]
fn a_folder_shows_the_most_urgent_state_in_it() {
    let mixed = output(&MIXED);
    let status = Status::read(&mixed).unwrap();
    let summary = "main ↑2 ↓1 · 1 conflict · 2 modified · 4 staged · 2 untracked";
    assert_eq!(status.summary(), summary);
    assert_eq!(status.upstream(), Some("origin/main"));
    let top = named(&[
        ("build", GitState::Ignored),
        ("c.txt", GitState::Modified),
        ("deep", GitState::Conflict),
        ("docs", GitState::Added),
        ("loose.txt", GitState::Untracked),
        ("new file.txt", GitState::Added),
        ("src", GitState::Modified),
        ("untracked", GitState::Untracked),
    ]);
    let (names, others) = in_folder(&status, "");
    assert_eq!(others, GitState::None);
    // The old name's folder has a staged change, which is more urgent than something new.
    let docs = names.iter().find(|entry| entry.0 == "docs").unwrap().1;
    assert_eq!(docs, GitState::Staged);
    let without = |names: Vec<(String, GitState)>| {
        names.into_iter().filter(|entry| entry.0 != "docs").collect::<Vec<_>>()
    };
    assert_eq!(without(names), without(top));
    let src = [("a.c", GitState::Modified), ("a.o", GitState::Ignored), ("b.c", GitState::Staged)];
    assert_eq!(in_folder(&status, "src"), (named(&src), GitState::None));
    assert_eq!(in_folder(&status, "untracked/sub"), (vec![], GitState::Untracked));
    assert_eq!(in_folder(&status, "build"), (vec![], GitState::Ignored));
}

/// Such as one from a disk that allows longer ones: it is deleted here, and must not cost the others.
#[test]
fn a_name_that_no_file_can_have_is_left_out() {
    let long = format!("1 .D N... 100644 100644 000000 aaaa bbbb {}", "x".repeat(256));
    let output = output(&[&long, "? new"]);
    let (names, _) = in_folder(&Status::read(&output).unwrap(), "");
    assert_eq!(names, named(&[("new", GitState::Untracked)]));
}

#[test]
fn one_path_has_its_own_state() {
    let mixed = output(&MIXED);
    let status = Status::read(&mixed).unwrap();
    for (path, expected) in [
        ("", GitState::Conflict),
        ("docs", GitState::Staged),
        ("src/a.o", GitState::Ignored),
        ("README", GitState::None),
        ("build/x/y", GitState::Ignored),
        ("deep/x", GitState::Conflict),
    ] {
        assert_eq!(status.of(OsStr::new(path)), expected, "{path}");
    }
}

#[test]
fn a_line_sums_it_up() {
    let commit = "# branch.oid abcdef1234567";
    let gone = "1 .D N... 100644 100644 000000 aaaa bbbb gone.c";
    for (records, expected) in [
        (
            vec!["# branch.oid (initial)", "# branch.head main", "? README"],
            "main (no commits yet) · 1 untracked",
        ),
        (vec![commit, "# branch.head (detached)", gone], "detached at abcdef1 · 1 modified"),
        (vec![commit, "# branch.head work"], "work · clean"),
        (vec![], "detached · clean"),
    ] {
        assert_eq!(Status::read(&output(&records)).unwrap().summary(), expected);
    }
    let odd = b"# branch.oid abcdef1234567\0# branch.head caf\xe9\0";
    assert_eq!(Status::read(odd).unwrap().summary(), "caf\u{fffd} · clean");
}

#[test]
fn anything_unexpected_is_refused() {
    for bad in [
        "? a",
        "1 .X N... 100644 100644 100644 aaaa bbbb a\0",
        "1 .M N... 100644 a\0",
        "1 .M N...  100644 100644 aaaa bbbb a b\0",
        "? /etc/passwd\0",
        "? a/../b\0",
        "? ./a\0",
        "? a//b\0",
        "? a//\0",
        "? \0",
        "1 .M N... 100644 100644 100644 aaaa bbbb dir/\0",
        "2 R. N... 100644 100644 100644 aaaa bbbb R100 new\0",
        "2 R. N... 100644 100644 100644 aaaa bbbb R100 new\0../old\0",
        "x thing\0",
        "\0",
        "?x\0",
        "# branch.ab +1\0",
        "# branch.ab +a -1\0",
        "# branch.ab +1 -1 -1\0",
        "# branch.ab ++1 -1\0",
        "# branch.ab +4294967296 -1\0",
        "# branch.oid xyz\0",
    ] {
        let refused = Status::read(bad.as_bytes()).map(|status| status.summary());
        assert_eq!(refused.unwrap_err().kind, Kind::InvalidData, "{bad:?}");
    }
}

/// In the C version's words.
#[test]
fn an_unknown_record_is_told_from_a_broken_one() {
    let said = |output: &str| Status::read(output.as_bytes()).map(drop).unwrap_err().text;
    for (output, what) in [("\0", "record type"), ("x thing\0", "record type"), ("?x\0", "record")]
    {
        assert_eq!(said(output), format!("Unexpected git output: {what}"), "{output:?}");
    }
}

proptest! {
    #[test]
    fn whatever_is_a_name_comes_back(names in prop::collection::btree_set("[^/\0]{1,20}", 1..9)) {
        let names: Vec<&String> = names.iter().filter(|name| !matches!(&***name, "." | "..")).collect();
        let records: Vec<String> = names.iter().map(|name| format!("? in/{name}")).collect();
        let records: Vec<&str> = records.iter().map(String::as_str).collect();
        let all = output(&records);
        let (found, _) = in_folder(&Status::read(&all).unwrap(), "in");
        let expected: Vec<_> = names.iter().map(|&name| (name.clone(), GitState::Untracked)).collect();
        prop_assert_eq!(found, expected);
    }
}
