//! Bytes in URIs: `%` escapes, and `file:` URIs.

use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::{Path, PathBuf};

/// What stands for itself in any part of a URI, with the letters and digits.
const UNRESERVED: &[u8] = b"-._~";
/// What does in the path of a `file:` URI, as other file managers write it.
const IN_FILE_PATH: &[u8] = b"-_.!~*'():@&=+$,/";

fn escape_but(bytes: &[u8], kept: &[&[u8]]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &byte in bytes {
        if byte.is_ascii_alphanumeric() || kept.iter().any(|some| some.contains(&byte)) {
            out.push(char::from(byte));
        } else {
            out.push('%');
            let digits = [byte >> 4, byte & 15].into_iter();
            let digits = digits.filter_map(|digit| char::from_digit(digit.into(), 16));
            out.extend(digits.map(|digit| digit.to_ascii_uppercase()));
        }
    }
    out
}

/// Every byte that isn't unreserved as `%XX`, except those in `kept`.
pub(crate) fn escape(bytes: &[u8], kept: &[u8]) -> String {
    escape_but(bytes, &[UNRESERVED, kept])
}

/// The bytes that `text` stands for. None if an escape is broken or hides a NUL or a byte in
/// `refused`.
pub(crate) fn unescape(text: &[u8], refused: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.iter();
    let digit = |bytes: &mut std::slice::Iter<'_, u8>| {
        bytes.next().and_then(|&d| char::from(d).to_digit(16)).and_then(|d| u8::try_from(d).ok())
    };
    while let Some(&byte) = bytes.next() {
        if byte != b'%' {
            out.push(byte);
            continue;
        }
        let high = digit(&mut bytes)?;
        let hidden = high.checked_mul(16)?.checked_add(digit(&mut bytes)?)?;
        if hidden == 0 || refused.contains(&hidden) {
            return None;
        }
        out.push(hidden);
    }
    Some(out)
}

/// Does every `%` have its two digits?
pub(crate) fn has_whole_escapes(text: &str) -> bool {
    text.split('%').skip(1).all(|after| {
        after.as_bytes().get(..2).is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit))
    })
}

/// The `file:` URI of an absolute path.
#[must_use]
pub fn to_file_uri(path: &Path) -> String {
    format!("file://{}", escape_but(path.as_os_str().as_bytes(), &[IN_FILE_PATH]))
}

/// The bytes that `text` stands for. None if an escape is broken or hides a NUL.
#[must_use]
pub fn unescape_all(text: &str) -> Option<Vec<u8>> {
    unescape(text.as_bytes(), b"")
}

/// The path of a `file:` URI for something on this machine.
#[must_use]
pub fn file_path(uri: &str) -> Option<PathBuf> {
    let (host, path) = from_file_uri(uri.as_bytes())?;
    (host.is_empty() || host == b"localhost").then_some(path)
}

/// The path in a `file:` URI and the machine that it names, if any: never to be ignored, or
/// another machine's file would become the one of the same path here.
pub(crate) fn from_file_uri(uri: &[u8]) -> Option<(Vec<u8>, PathBuf)> {
    let (scheme, rest) = uri.split_at_checked(5)?;
    if !scheme.eq_ignore_ascii_case(b"file:") || !rest.starts_with(b"/") {
        return None;
    }
    // A question to a server or a place in the file mean nothing here; a name has them escaped.
    let rest = rest.split(|byte| b"?#".contains(byte)).next().unwrap_or_default();
    let (host, path) = match rest.strip_prefix(b"//") {
        Some(named) => named.split_at_checked(named.iter().position(|&byte| byte == b'/')?)?,
        None => (&b""[..], rest),
    };
    // An escaped '/' would be part of a name, which no name can have.
    let path = unescape(path, b"/")?;
    Some((unescape(host, b"")?, PathBuf::from(OsString::from_vec(path))))
}
