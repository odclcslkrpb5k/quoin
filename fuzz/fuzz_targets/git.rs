//! What `git status` says, with anybody's file names in it: any answer will do but a panic, and what is
//! shown of it can be a file's name.
#![no_main]

use std::ffi::OsStr;

use libfuzzer_sys::fuzz_target;
use watch::git::Status;

fuzz_target!(|data: &[u8]| {
    let Ok(status) = Status::read(data) else { return };
    assert!(!status.summary().is_empty() && !status.branch().is_empty());
    for folder in ["", "src", "deep/x"] {
        let (names, others) = status.in_folder(OsStr::new(folder));
        assert!(names.is_sorted_by(|a, b| a.0 < b.0), "a name twice");
        for (name, state) in names {
            base::check_name(&name).expect("the name of a file");
            let path = if folder.is_empty() {
                name
            } else {
                let mut path = OsStr::new(folder).to_owned();
                path.push("/");
                path.push(name);
                path
            };
            assert_eq!(status.of(&path), state);
        }
        let _none = others;
    }
});
