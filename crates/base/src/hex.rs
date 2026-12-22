//! Names and paths as hexadecimal digits: where only plain text goes, and no shell or file format may
//! read anything into them.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};

/// Two lowercase digits for each byte.
#[must_use]
pub fn to_hex(name: &OsStr) -> String {
    let digit = |four_bits: u8| char::from_digit(u32::from(four_bits), 16).unwrap_or('0');
    name.as_bytes().iter().flat_map(|byte| [digit(byte >> 4), digit(byte & 0xF)]).collect()
}

/// What `to_hex` made. `None` if it is no such thing, or nothing a name or a path can be.
#[must_use]
pub fn from_hex(hex: &OsStr) -> Option<OsString> {
    let digit = |digit: u8| match digit {
        b'0'..=b'9' => digit.checked_sub(b'0'),
        b'a'..=b'f' => digit.checked_sub(b'a')?.checked_add(10),
        _ => None,
    };
    let (pairs, rest) = hex.as_bytes().as_chunks::<2>();
    let bytes = pairs.iter().map(|&[high, low]| {
        let byte = digit(high)?.checked_mul(16)?.checked_add(digit(low)?)?;
        (byte != 0).then_some(byte)
    });
    let bytes: Vec<u8> = bytes.collect::<Option<_>>()?;
    (rest.is_empty() && !bytes.is_empty()).then(|| OsString::from_vec(bytes))
}
