//! `AppImage`s of type 2: an ELF program with a squashfs image straight after it.

/// How much of the start of the file [`image_offset`] needs: a 64-bit ELF header. A 32-bit one is
/// shorter, but no program is, so asking for this much refuses nothing real.
pub const HEADER_LEN: usize = 64;

/// The `N` bytes at `at`, when they are there.
fn field<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..)?.first_chunk().copied()
}

/// Where the image starts in an `AppImage` of `size` bytes that begins with `header`: where the
/// program ends, which is after its section headers. `None` when it isn't an `AppImage` of type 2,
/// or when nothing follows the program.
#[must_use]
pub fn image_offset(header: &[u8; HEADER_LEN], size: u64) -> Option<u64> {
    // Little-endian (the 1), and the AppImage mark in the padding of the ELF identification.
    let [0x7f, b'E', b'L', b'F', class, 1, _, _, b'A', b'I', 2, ..] = header else {
        return None;
    };
    // Where the section headers are, how long each is, and how many: e_shoff, e_shentsize, e_shnum.
    let (table, length, count) = match class {
        1 => (u64::from(u32::from_le_bytes(field(header, 0x20)?)), 0x2e, 0x30),
        2 => (u64::from_le_bytes(field(header, 0x28)?), 0x3a, 0x3c),
        _ => return None,
    };
    let length = u64::from(u16::from_le_bytes(field(header, length)?));
    let count = u64::from(u16::from_le_bytes(field(header, count)?));
    let end = table.checked_add(length.checked_mul(count)?)?;
    (end < size).then_some(end)
}
