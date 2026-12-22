//! `AppStream` metadata: the newest release's version, which is the first `<release version="...">`
//! in `<component><releases>` (the specification has them newest first). Just enough XML for that:
//! elements, attributes, comments, and the five entities XML itself has.

/// What reading a file came to.
#[derive(Debug, PartialEq, Eq)]
pub enum Found {
    /// The newest release's version. What comes after it isn't looked at.
    Version(String),
    /// The file is sound, as far as this looks, and names no version.
    Nothing,
    /// It isn't XML, up to where a version would have counted.
    Broken,
}

/// The version of the newest release in `xml`.
#[must_use]
pub fn version(xml: &[u8]) -> Found {
    // Text up to the first byte that isn't UTF-8 still counts, as anything before an error does.
    let valid = xml.utf8_chunks().next().map_or("", |chunk| chunk.valid());
    let whole = valid.len() == xml.len();
    match first_release(valid) {
        Some(Found::Nothing) if !whole || xml.is_empty() => Found::Broken,
        Some(found) => found,
        None => Found::Broken,
    }
}

/// `None` when the XML is broken before a version was found.
fn first_release(xml: &str) -> Option<Found> {
    let mut open: Vec<&str> = Vec::new();
    let mut in_releases = false;
    let mut rest = xml;
    while let Some((_text, tag)) = rest.split_once('<') {
        if let Some(comment) = tag.strip_prefix("!--") {
            rest = comment.split_once("-->")?.1;
        } else if let Some(data) = tag.strip_prefix("![CDATA[") {
            rest = data.split_once("]]>")?.1;
        } else if let Some(instruction) = tag.strip_prefix('?') {
            rest = instruction.split_once("?>")?.1;
        } else if let Some(declaration) = tag.strip_prefix('!') {
            rest = after_declaration(declaration)?;
        } else if let Some(end) = tag.strip_prefix('/') {
            let (name, after) = end.split_once('>')?;
            if open.pop()? != name.trim_ascii_end() {
                return None;
            }
            if open.len() == 1 {
                in_releases = false;
            }
            rest = after;
        } else {
            let (element, after) = Element::read(tag)?;
            let release = open.len() == 2 && in_releases && element.name == "release";
            if release && let Some(version) = element.version {
                return Some(Found::Version(version));
            }
            if !element.closed {
                if open.len() == 1 && element.name == "releases" {
                    in_releases = true;
                }
                open.push(element.name);
            }
            rest = after;
        }
    }
    open.is_empty().then_some(Found::Nothing)
}

/// What follows a `<!DOCTYPE ...>`, which may hold declarations of its own in brackets.
fn after_declaration(text: &str) -> Option<&str> {
    let mut depth = 0_usize;
    for (at, c) in text.char_indices() {
        match c {
            '[' => depth = depth.saturating_add(1),
            ']' => depth = depth.saturating_sub(1),
            '>' if depth == 0 => return text.get(at..)?.strip_prefix('>'),
            _ => {}
        }
    }
    None
}

struct Element<'a> {
    name: &'a str,
    version: Option<String>,
    /// `<name/>`: it has no contents, and no end tag.
    closed: bool,
}

/// Can't be in a name, or ends it.
fn ends_name(c: char) -> bool {
    c.is_ascii_whitespace() || matches!(c, '=' | '/' | '>' | '<' | '"' | '\'')
}

fn name(text: &str) -> Option<(&str, &str)> {
    let (name, rest) = text.split_at_checked(text.find(ends_name)?)?;
    let starts = name.starts_with(|c: char| c.is_alphabetic() || matches!(c, '_' | ':'));
    let sound = name.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | ':' | '-' | '.'));
    (starts && sound).then_some((name, rest))
}

impl<'a> Element<'a> {
    /// The element that starts after a `<`, and what follows it.
    fn read(tag: &'a str) -> Option<(Self, &'a str)> {
        let (element, mut rest) = name(tag)?;
        let mut version = None;
        loop {
            rest = rest.trim_ascii_start();
            if let Some(after) = rest.strip_prefix('>') {
                return Some((Self { name: element, version, closed: false }, after));
            }
            if let Some(after) = rest.strip_prefix("/>") {
                return Some((Self { name: element, version, closed: true }, after));
            }
            let (attribute, after) = name(rest)?;
            let quoted = after.trim_ascii_start().strip_prefix('=')?.trim_ascii_start();
            let quote = quoted.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let (value, after) = quoted.strip_prefix(quote)?.split_once(quote)?;
            let value = plain(value)?;
            if attribute == "version" {
                version = Some(value);
            }
            rest = after;
        }
    }
}

/// An attribute's value with its entities undone; `None` when one is malformed or unknown.
fn plain(value: &str) -> Option<String> {
    if value.contains('<') {
        return None;
    }
    let mut parts = value.split('&');
    let mut text = parts.next()?.to_owned();
    for part in parts {
        let (entity, after) = part.split_once(';')?;
        text.push(match entity {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => numbered(entity.strip_prefix('#')?)?,
        });
        text.push_str(after);
    }
    Some(text)
}

/// The character `51` or `x33` stands for.
fn numbered(digits: &str) -> Option<char> {
    let (digits, radix) = digits.strip_prefix('x').map_or((digits, 10), |hex| (hex, 16));
    // from_str_radix would take a sign.
    if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(digits, radix).ok().filter(|n| *n != 0).and_then(char::from_u32)
}
