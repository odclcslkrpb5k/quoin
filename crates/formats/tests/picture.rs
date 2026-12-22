//! Icons at the size asked for. Kinds of PNG and exact sizes: tests/programs/appimage.py.

use formats::picture::{Picture, icon};
use proptest::prelude::*;

fn chunk(name: [u8; 4], data: &[u8]) -> Vec<u8> {
    let length = u32::try_from(data.len()).unwrap_or(0).to_be_bytes();
    let mut crc = u32::MAX;
    for byte in name.iter().chain(data) {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    [&length, &name, data, &(!crc).to_be_bytes()].concat()
}

/// An RGBA PNG of these rows, not compressed.
fn png(rows: &[Vec<[u8; 4]>]) -> Vec<u8> {
    let side = |length: usize| u32::try_from(length).unwrap_or(0).to_be_bytes();
    let raw: Vec<u8> = rows.iter().flat_map(|row| [vec![0], row.concat()].concat()).collect();
    let length = u16::try_from(raw.len()).unwrap_or(0);
    let zlib = [&[0x78, 1, 1][..], &length.to_le_bytes(), &(!length).to_le_bytes(), &raw, &[0; 4]];
    let header = [&side(rows.first().map_or(0, Vec::len))[..], &side(rows.len()), &[8, 6, 0, 0, 0]];
    [
        b"\x89PNG\r\n\x1a\n".to_vec(),
        chunk(*b"IHDR", &header.concat()),
        chunk(*b"IDAT", &zlib.concat()),
        chunk(*b"IEND", &[]),
    ]
    .concat()
}

const RED: [u8; 4] = [255, 0, 0, 255];
/// Clear, with a colour that must never be seen.
const CLEAR_GREEN: [u8; 4] = [0, 255, 0, 0];

#[test]
fn a_picture_of_the_size_asked_is_unchanged() {
    let rows = [vec![RED, CLEAR_GREEN], vec![[0, 0, 255, 128], [1, 2, 3, 255]]];
    let pixels = vec![0xffff_0000, 0, 0x8000_0080, 0xff01_0203];
    assert_eq!(icon(&png(&rows), 2), Some(Picture { width: 2, height: 2, pixels }));
}

#[test]
fn clear_pixels_leave_no_colour_behind() {
    let rows = vec![[vec![CLEAR_GREEN; 5], vec![RED; 5]].concat(); 10];
    for side in [1, 3, 7, 10, 33] {
        let shown = icon(&png(&rows), side).map(|p| p.pixels).unwrap_or_default();
        assert!(
            !shown.is_empty() && shown.iter().all(|p| p.trailing_zeros() >= 16),
            "{side}: {shown:x?}"
        );
    }
}

#[test]
fn shrinking_averages_every_pixel() {
    let row = [vec![[0, 0, 0, 255]; 8], vec![[255; 4]; 8]].concat();
    let striped: Vec<_> =
        (0..16).map(|y| row.iter().copied().cycle().skip(y * 8).take(16).collect()).collect();
    let shown = icon(&png(&striped), 1).map(|p| p.pixels);
    assert!(matches!(shown.as_deref(), Some([0xff7f_7f7f | 0xff80_8080])), "{shown:x?}");
}

/// An SVG of 10 by 10 around `inside`.
fn svg(inside: &str) -> String {
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' xmlns:x='http://www.w3.org/1999/xlink' \
         width='10' height='10'>{inside}</svg>"
    )
}

#[test]
fn an_svg_loads_nothing() {
    let square = "<rect width='10' height='10' fill='red'/>";
    let drawn = |inside: &str| {
        icon(svg(inside).as_bytes(), 4).is_some_and(|p| p.pixels.iter().any(|pixel| *pixel != 0))
    };
    assert!(drawn(square));
    let inner = svg(square).replace('<', "%3C").replace('>', "%3E").replace('\'', "%27");
    let link = format!("data:image/svg+xml,{inner}");
    assert!(!drawn(&format!("<image width='10' height='10' x:href='{link}'/>")));
}

#[test]
fn a_shape_like_a_line_still_has_a_pixel() {
    let shown = icon(&png(&[vec![RED; 200]]), 16).map(|p| (p.width, p.height));
    assert_eq!(shown, Some((16, 1)));
}

proptest! {
    #[test]
    fn it_fits_and_fills_the_square(width in 1_usize..40, height in 1_usize..40, side in 1_u32..=256) {
        let shown = icon(&png(&vec![vec![RED; width]; height]), side);
        let shown = shown.ok_or_else(|| TestCaseError::fail("nothing shown"))?;
        prop_assert_eq!(shown.width.max(shown.height), side);
        let along = if width > height { shown.width } else { shown.height };
        prop_assert_eq!(along, side);
        prop_assert!(shown.pixels.iter().all(|pixel| *pixel == 0xffff_0000));
    }

    #[test]
    fn damage_never_ends_the_program(at in 8_usize..200, to: u8, side in 1_u32..64) {
        let mut bytes = png(&vec![vec![RED; 6]; 5]);
        if let Some(byte) = bytes.get_mut(at) {
            *byte = to;
        }
        if let Some(shown) = icon(&bytes, side) {
            prop_assert!(shown.width <= side && shown.height <= side);
        }
    }
}
