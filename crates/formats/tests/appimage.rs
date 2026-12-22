//! Where an `AppImage`'s image starts, and that no header can put it outside the file.

use formats::appimage::{HEADER_LEN, image_offset};
use proptest::prelude::*;

/// A header of a marked program whose section headers are at `table`, `count` of `length` bytes.
fn header(class: u8, table: u64, length: u16, count: u16) -> [u8; HEADER_LEN] {
    let mut fields = vec![0x7f, b'E', b'L', b'F', class, 1, 1, 0, b'A', b'I', 2];
    let mut put = |at: usize, bytes: &[u8]| {
        fields.resize(at, 0);
        fields.extend_from_slice(bytes);
    };
    if class == 1 {
        put(0x20, &u32::try_from(table).unwrap_or(u32::MAX).to_le_bytes());
        put(0x2e, &length.to_le_bytes());
        put(0x30, &count.to_le_bytes());
    } else {
        put(0x28, &table.to_le_bytes());
        put(0x3a, &length.to_le_bytes());
        put(0x3c, &count.to_le_bytes());
    }
    put(HEADER_LEN, &[]);
    fields.try_into().unwrap_or([0; HEADER_LEN])
}

#[test]
fn the_image_follows_the_section_headers() {
    assert_eq!(image_offset(&header(2, 1000, 64, 3), 5000), Some(1192));
    assert_eq!(image_offset(&header(1, 1000, 40, 3), 5000), Some(1120));
}

#[test]
fn a_file_that_ends_with_its_program_has_no_image() {
    assert_eq!(image_offset(&header(2, 1000, 64, 3), 1193), Some(1192));
    assert_eq!(image_offset(&header(2, 1000, 64, 3), 1192), None);
    assert_eq!(image_offset(&header(2, u64::MAX, 1, 1), u64::MAX), None);
}

/// Each byte of the identification that is looked at counts by itself.
#[test]
fn only_a_marked_little_endian_program_is_one() {
    for at in [0, 1, 2, 3, 4, 5, 8, 9, 10] {
        let mut changed = header(2, 1000, 64, 3);
        if let Some(byte) = changed.get_mut(at) {
            *byte = 0xee;
        }
        assert_eq!(image_offset(&changed, 5000), None, "byte {at}");
    }
}

proptest! {
    #[test]
    fn the_image_starts_inside_the_file(
        class in 0_u8..4, table: u64, length: u16, count: u16, size: u64,
    ) {
        if let Some(start) = image_offset(&header(class, table, length, count), size) {
            prop_assert!(start < size);
        }
    }
}
