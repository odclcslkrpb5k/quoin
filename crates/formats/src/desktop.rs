//! `.desktop` files, by the freedesktop specification, as strictly as `GLib` reads them: a line that
//! is neither a comment, a group nor a key makes the whole file unreadable.

/// The value of `key` in the group `[Desktop Entry]`, its escapes undone, for each of `keys`. All
/// `None` when the file is malformed. A key given twice counts the second time.
#[must_use]
pub fn entry<const N: usize>(text: &[u8], keys: [&str; N]) -> [Option<String>; N] {
    read(text, keys).unwrap_or([const { None }; N])
}

fn read<const N: usize>(text: &[u8], keys: [&str; N]) -> Option<[Option<String>; N]> {
    let mut found = [const { None }; N];
    let mut group: Option<&[u8]> = None;
    for line in text.split(|b| *b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line).trim_ascii_start();
        if line.is_empty() || line.starts_with(b"#") {
            continue;
        }
        if let Some(header) = line.strip_prefix(b"[") {
            let name = header.trim_ascii_end().strip_suffix(b"]")?;
            if name.is_empty() || name.iter().any(|b| b.is_ascii_control() || b"[]".contains(b)) {
                return None;
            }
            group = Some(name);
            continue;
        }
        let equals = line.iter().position(|b| *b == b'=')?;
        let (key, value) = line.split_at_checked(equals)?;
        let (key, value) = (key.trim_ascii_end(), value.strip_prefix(b"=")?.trim_ascii_start());
        // `Name`, or `Name[de]` for one language.
        let bare = match key.strip_suffix(b"]") {
            Some(localised) => localised.split(|b| *b == b'[').next()?,
            None => key,
        };
        if bare.is_empty() || bare.iter().any(|b| b"[]".contains(b)) {
            return None;
        }
        // A key before any group makes the file unreadable too.
        if group? != b"Desktop Entry" {
            continue;
        }
        for (want, slot) in keys.iter().zip(&mut found) {
            if key == want.as_bytes() {
                *slot = str::from_utf8(value).ok().and_then(unescape);
            }
        }
    }
    Some(found)
}

/// `\s`, `\n`, `\t`, `\r` and `\\`; a value with any other escape counts as missing.
fn unescape(value: &str) -> Option<String> {
    let mut plain = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            plain.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => plain.push(' '),
            Some('n') => plain.push('\n'),
            Some('t') => plain.push('\t'),
            Some('r') => plain.push('\r'),
            Some('\\') => plain.push('\\'),
            _ => return None,
        }
    }
    Some(plain)
}
