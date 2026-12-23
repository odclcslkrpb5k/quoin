//! What Quoin and quoin-serve say to each other over ssh (docs/remote-plan.md, section 4). Pure:
//! bytes in, [`Message`]s out, and back. Fuzzed.
//!
//! The server's first line is text ([`greeting`]), so that junk printed by a shell's startup files is
//! recognised as such. Then both sides send frames:
//!
//! ```text
//! u32 length | u8 kind | u64 channel | payload      little-endian; length counts all after itself
//! ```
//!
//! **What is decoded came from another machine and is not trusted.** Lengths are checked against what
//! is there, names must be names, numbers in their range, and a payload has to be used up. Anything
//! else is [`Malformed`], and ends the connection: nothing is guessed.
//!
//! Both sides ask for files: the window's to copy from there, the server's job to copy from here. The
//! server's requests use channels with [`SERVER_CHANNEL`] set, so the two never meet.

mod decode;
mod encode;
mod frame;
mod message;

pub use decode::decode;
pub use encode::{Unsendable, encode, encode_data};
pub use frame::{Frame, FromServer, Greeting, greeting, next_frame, read_greeting};
pub use message::{Hello, Message, Question, Work, fits_in_a_job};

/// The version of the format. Both sides are always of the same build, as quoin-serve comes from the
/// window's machine, so this changes only with the format, and another one is refused.
pub const VERSION: u32 = 4;
/// Set in the channels of the server's own requests.
pub const SERVER_CHANNEL: u64 = 1 << 63;
/// The longest frame, without its length.
pub const FRAME_MAX: usize = 1 << 20;
/// Bytes of a file in one frame, at most.
pub const DATA_MAX: usize = 64 * 1024;

/// The bytes of a frame before its payload that its length counts: the kind and the channel.
const HEADER: usize = 9;
/// The longest path, without the NUL that Linux counts.
pub const PATH_MAX: usize = 4095;
/// The longest name of a build, which is a git hash.
const BUILD_MAX: usize = 64;
/// The longest machine id; they have 32 characters.
const MACHINE_MAX: usize = 64;
/// The longest name of a user or a group.
const USER_MAX: usize = 255;
/// The longest text to be shown, in bytes: a message, a branch, a commit's subject.
const TEXT_MAX: usize = 1024;
/// The latest time of a commit, in seconds: the end of the year 9999.
const COMMIT_TIME_MAX: i64 = 253_402_300_799;
/// Error codes are below this; there are about 50.
const ERROR_CODES: u32 = 100;

/// What came isn't what Quoin would send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Malformed;

impl std::fmt::Display for Malformed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("The other side sent something malformed")
    }
}

impl std::error::Error for Malformed {}
