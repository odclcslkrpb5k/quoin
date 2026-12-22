//! Names of files: which are allowed, and what a second one of the same name is called.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};

use crate::{Error, Kind};

/// The longest name, in bytes, that Linux takes.
pub const NAME_MAX: usize = 255;

/// Is this one name, and not a path or nothing?
///
/// # Errors
/// `InvalidFilename` or `FilenameTooLong`.
pub fn check_name(name: &OsStr) -> Result<(), Error> {
    let bytes = name.as_bytes();
    if matches!(bytes, b"" | b"." | b"..") || bytes.contains(&b'/') || bytes.contains(&0) {
        let text = format!("\"{}\" is not a valid file name", name.display());
        return Err(Error::new(Kind::InvalidFilename, text));
    }
    if bytes.len() > NAME_MAX {
        return Err(Error::new(Kind::FilenameTooLong, "Name too long"));
    }
    Ok(())
}

/// Where the extension starts. A leading dot is no extension, and ".tar.gz" is one.
fn extension_at(name: &[u8]) -> usize {
    let after_first = name.get(1..).unwrap_or_default();
    let tar = after_first.windows(5).position(|part| part == b".tar.");
    tar.or_else(|| after_first.iter().rposition(|&byte| byte == b'.'))
        .map_or(name.len(), |at| at.saturating_add(1))
}

/// The n-th alternative to `name`: "a.txt" gives "a (n).txt", "x.tar.gz" gives "x (n).tar.gz".
#[must_use]
pub fn numbered_name(name: &OsStr, n: u32) -> OsString {
    let bytes = name.as_bytes();
    let (stem, extension) = bytes.split_at_checked(extension_at(bytes)).unwrap_or((bytes, b""));
    OsString::from_vec([stem, format!(" ({n})").as_bytes(), extension].concat())
}
