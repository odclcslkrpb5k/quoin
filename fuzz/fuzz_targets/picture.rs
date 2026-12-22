//! Any bytes as an icon: a picture that fits, with no colour brighter than its opacity.
//!
//! A panic inside the SVG packages is found here too, though the program survives those.
#![no_main]

use formats::picture::icon;
use libfuzzer_sys::fuzz_target;

/// The size asked for, in pixels: small, so that the time goes to decoding.
const SIDE: u32 = 48;

fuzz_target!(|data: &[u8]| {
    if let Some(shown) = icon(data, SIDE) {
        assert_eq!(shown.width.max(shown.height), SIDE);
        assert_eq!(shown.pixels.len(), (shown.width * shown.height) as usize);
        for [alpha, colours @ ..] in shown.pixels.iter().map(|pixel| pixel.to_be_bytes()) {
            assert!(colours.iter().all(|colour| *colour <= alpha));
        }
    }
});
