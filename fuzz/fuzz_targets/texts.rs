//! Any bytes as a `.desktop` file and as `AppStream` metadata.
#![no_main]

use formats::{appstream, desktop};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let [name, icon] = desktop::entry(data, ["Name", "Icon"]);
    // A value is no longer than the file: escapes only shrink.
    assert!([name, icon].into_iter().flatten().all(|value| value.len() < data.len()));
    if let appstream::Found::Version(version) = appstream::version(data) {
        assert!(version.len() < data.len());
    }
});
