//! Frames, and the line of text before them.

use crate::{BUILD_MAX, FRAME_MAX, HEADER, Malformed, VERSION};

/// What the server's first line starts with.
const MAGIC: &[u8] = b"QUOIN-SERVE ";
/// The longest first line.
const GREETING_MAX: usize = 256;
/// The digits of a version, at most: more would not fit its number.
const VERSION_DIGITS: usize = 9;

/// The numbers of the kinds of message. They are part of the format.
macro_rules! kinds {
    ($($name:ident = $number:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum Kind { $($name,)* }

        impl Kind {
            pub(crate) const fn number(self) -> u8 {
                match self { $(Self::$name => $number,)* }
            }

            const fn from_number(number: u8) -> Option<Self> {
                match number { $($number => Some(Self::$name),)* _ => None }
            }
        }
    };
}

kinds! {
    Hello = 1, Scan = 2, Info = 3, Failed = 4, Pong = 5, Listing = 6, Stated = 7, Data = 8, End = 9,
    Removed = 10, Question = 11, Progress = 12, Created = 13, Done = 14, Resolved = 15,
    Uploaded = 16, Git = 17,
    Watch = 64, Unwatch = 65, GetInfo = 66, Ping = 67, List = 68, Lstat = 69, Read = 70, Credit = 71,
    Cancel = 72, Remove = 73, Session = 74, Forget = 75, Sources = 76, Job = 77, Answer = 78,
    Resolve = 79,
}

/// A frame as it arrived, not looked into yet.
#[derive(Clone, Copy, Debug)]
pub struct Frame<'a> {
    pub channel: u64,
    /// Bytes taken from the input, the length included.
    pub size: usize,
    pub(crate) kind: Kind,
    pub(crate) payload: &'a [u8],
}

/// The frame at the start of `input`; `None` until all of it is there.
///
/// # Errors
/// `Malformed`, as soon as its length or kind can't be right.
pub fn next_frame(input: &[u8]) -> Result<Option<Frame<'_>>, Malformed> {
    let Some((length, rest)) = input.split_first_chunk() else { return Ok(None) };
    let length = usize::try_from(u32::from_le_bytes(*length)).or(Err(Malformed))?;
    if !(HEADER..=FRAME_MAX).contains(&length) {
        return Err(Malformed);
    }
    let Some(&kind) = rest.first() else { return Ok(None) };
    let kind = Kind::from_number(kind).ok_or(Malformed)?;
    let Some(((_, body), _)) =
        rest.split_at_checked(length).map(|(body, after)| (body.split_at(1), after))
    else {
        return Ok(None);
    };
    let (channel, payload) = body.split_first_chunk().ok_or(Malformed)?;
    let channel = u64::from_le_bytes(*channel);
    Ok(Some(Frame { channel, size: length.saturating_add(4), kind, payload }))
}

/// The server's first line.
#[must_use]
pub fn greeting(build: &str) -> Vec<u8> {
    let version = VERSION.to_string();
    [MAGIC, version.as_bytes(), b" ", build.as_bytes(), b"\n"].concat()
}

/// What the first line says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Greeting {
    pub version: u32,
    pub build: String,
}

/// What the start of the server's output is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FromServer {
    /// Ours, and the bytes that the line took.
    Greeting(Greeting, usize),
    /// The line isn't complete yet.
    Incomplete,
    /// Something else is talking.
    Other,
}

/// Reads the server's first line.
#[must_use]
pub fn read_greeting(input: &[u8]) -> FromServer {
    let start = input.get(..GREETING_MAX).unwrap_or(input);
    let Some(length) = start.iter().position(|&byte| byte == b'\n') else {
        return if input.len() < GREETING_MAX { FromServer::Incomplete } else { FromServer::Other };
    };
    match start.get(..length).and_then(parse_greeting) {
        Some(greeting) => FromServer::Greeting(greeting, length.saturating_add(1)),
        None => FromServer::Other,
    }
}

fn parse_greeting(line: &[u8]) -> Option<Greeting> {
    let (version, build) = str::from_utf8(line.strip_prefix(MAGIC)?).ok()?.split_once(' ')?;
    let is_number = version.len() <= VERSION_DIGITS && version.bytes().all(|b| b.is_ascii_digit());
    if !is_number || !is_build(build) {
        return None;
    }
    Some(Greeting { version: version.parse().ok()?, build: build.to_owned() })
}

/// Could this be a build's name? A git hash, "-dirty" and the like after it, or a word.
pub(crate) fn is_build(build: &str) -> bool {
    let is_allowed = |b: u8| b.is_ascii_digit() || b.is_ascii_lowercase() || b == b'-';
    (1..=BUILD_MAX).contains(&build.len()) && build.bytes().all(is_allowed)
}
