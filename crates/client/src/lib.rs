//! What the window has others do: here, the connections to other machines. Nothing in this crate knows
//! of a window: news comes by functions that are given to it, called on threads of its own, and the
//! window's pass it on as messages.

mod clock;
mod connection;
mod download;
mod edits;
mod install;
mod job;
mod live;
mod machines;
mod opening;
mod record;
mod ssh;
mod usage;

pub use connection::{Connection, Ended, Met, News, State, Times, Watching};
pub use edits::{EditNews, Edited, Edits, Notice, Opener, Patience, Saving, Settle};
pub use job::{Done, Fetched, Job, Pasted, Report, Task, Tools, are_on_one_machine};
pub use live::{FolderNews, LiveFolder};
pub use machines::Machines;
pub use opening::{Starter, Together};
pub use ssh::Ssh;

/// What the system said, in Quoin's words.
fn system(why: &std::io::Error) -> base::Error {
    base::Error::from_errno(why.raw_os_error().unwrap_or_default())
}
