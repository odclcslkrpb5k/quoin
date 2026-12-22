//! Any bytes as a whole `AppImage`: what comes back is fit to show.
#![no_main]

use formats::appimage;
use libfuzzer_sys::fuzz_target;

#[derive(Debug)]
struct Bytes<'a>(&'a [u8]);

impl squashfs::ReadAt for Bytes<'_> {
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> bool {
        let start = usize::try_from(offset).ok();
        let found = start.and_then(|at| self.0.get(at..)?.get(..buf.len()));
        found.map(|found| buf.copy_from_slice(found)).is_some()
    }
}

fuzz_target!(|data: &[u8]| {
    if let Ok(about) = appimage::read(Bytes(data), data.len() as u64) {
        for text in [about.name, about.version].into_iter().flatten() {
            assert!(!text.is_empty() && text.chars().count() <= 200, "{text:?}");
            assert!(text.chars().all(|c| c >= ' '), "{text:?}");
        }
        assert!(about.icon.is_none_or(|icon| icon.len() <= 4 << 20));
    }
});
