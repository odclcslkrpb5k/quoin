//! Any bytes as a squashfs image: every file at its top read, within the limit given.
#![no_main]

use libfuzzer_sys::fuzz_target;

/// The most read of one file, in bytes.
const MOST: usize = 1 << 20;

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
    let Ok(mut image) = squashfs::Image::open(Bytes(data), 0, data.len() as u64) else { return };
    for name in image.root_names().unwrap_or_default().iter().take(16) {
        if let Ok(file) = image.read(name, MOST) {
            assert!(file.len() <= MOST);
        }
    }
});
