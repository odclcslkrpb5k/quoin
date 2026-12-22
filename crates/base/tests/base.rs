//! Names, errors, and whether a file is still what it was.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStringExt as _;

use base::{Details, Error, Kind, NAME_MAX, check_name, from_hex, numbered_name, to_hex};
use proptest::prelude::*;

#[test]
fn a_name_is_one_name() {
    for good in ["a", ".bashrc", "...", "a b", "ü"] {
        assert_eq!(check_name(OsStr::new(good)), Ok(()), "{good}");
    }
    for bad in ["", ".", "..", "a/b", "/", "a\0b"] {
        let kind = check_name(OsStr::new(bad)).map_err(|why| why.kind);
        assert_eq!(kind, Err(Kind::InvalidFilename), "{bad:?}");
    }
    assert_eq!(check_name(OsStr::new(&"x".repeat(NAME_MAX))), Ok(()));
    let long = check_name(OsStr::new(&"x".repeat(NAME_MAX + 1)));
    assert_eq!(long.map_err(|why| why.kind), Err(Kind::FilenameTooLong));
}

#[test]
fn the_number_goes_before_the_extension() {
    let second = |name: &str| numbered_name(OsStr::new(name), 2);
    assert_eq!(second("a.txt"), "a (2).txt");
    assert_eq!(second("x.tar.gz"), "x (2).tar.gz");
    assert_eq!(second(".bashrc"), ".bashrc (2)");
    assert_eq!(second(".tar.gz"), ".tar (2).gz");
    assert_eq!(second("a."), "a (2).");
    assert_eq!(second(""), " (2)");
}

#[test]
fn a_kind_survives_the_way_to_another_machine() {
    for code in 0..60 {
        let kind = Kind::from_code(code);
        assert!(kind.code() == code || kind == Kind::Failed, "{code}");
    }
}

#[test]
fn an_error_is_told_in_words_alone() {
    let why = Error::from_errno(libc::EACCES);
    assert_eq!((why.kind, why.text.as_str()), (Kind::PermissionDenied, "Permission denied"));
    assert_eq!(why.during("Can't read a").to_string(), "Can't read a: Permission denied");
}

#[test]
fn only_what_is_unchanged_may_go() {
    let file = Details {
        mode: libc::S_IFREG | 0o644,
        nlink: 1,
        ino: 5,
        ctime_ns: 7,
        ..Details::default()
    };
    let same = |was: &Details, now: Details| was.listed().is_unchanged(&now);
    assert!(same(&file, file.clone()));
    assert!(same(&file, Details { ino: 6, ..file.clone() }), "FAT numbers them anew");
    assert!(!same(&file, Details { ctime_ns: 8, ..file.clone() }), "written");
    assert!(!same(&file, Details { size: 1, ..file.clone() }));
    assert!(!same(&file, Details { mtime_ns: 1, ..file.clone() }));
    assert!(!same(&file, Details { dev: 1, ..file.clone() }));
    assert!(!same(&file, Details { mode: libc::S_IFLNK, ..file.clone() }));
    // Another name of it went, maybe by this very move.
    let linked = Details { nlink: 2, ..file };
    assert!(same(&linked, Details { nlink: 1, ctime_ns: 8, ..linked.clone() }));
    assert!(!same(&linked, Details { ino: 6, ctime_ns: 8, ..linked.clone() }));
    let folder = Details { mode: libc::S_IFDIR, ..Details::default() };
    assert!(same(&folder, Details { ctime_ns: 9, size: 9, ..folder.clone() }));
}

#[test]
fn only_what_is_hexadecimal_is_read() {
    for wrong in ["", "6", "6A", "6g", "6 ", "+6", "00", "2f00"] {
        assert_eq!(from_hex(OsStr::new(wrong)), None, "{wrong}");
    }
    assert_eq!(to_hex(OsStr::new("/a\u{ff}")), "2f61c3bf");
}

proptest! {
    #[test]
    fn hexadecimal_keeps_every_byte(name in prop::collection::vec(1_u8.., 1..40)) {
        let name = OsString::from_vec(name);
        prop_assert_eq!(from_hex(OsStr::new(&to_hex(&name))), Some(name));
    }

    #[test]
    fn an_alternative_name_keeps_every_byte(name in "[a-z.]{0,12}", n in 1_u32..200) {
        let other = numbered_name(OsStr::new(&name), n).into_string().expect("still text");
        let number = format!(" ({n})");
        prop_assert_eq!(other.replacen(&number, "", 1), name);
    }
}
