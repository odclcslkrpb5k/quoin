//! What the rest of Quoin agrees on: how a failure is told, what is known of a file or a folder, and
//! which names there may be. Pure: nothing here asks the system for anything.

mod choice;
mod details;
mod error;
mod folder;
mod git;
mod hex;
mod info;
mod names;
mod sync;
mod text;

pub use choice::Choice;
pub use details::{Details, Listed, Token, Type};
pub use error::{Error, Kind};
pub use folder::{Entry, EntryKind, Scan};
pub use git::{GitCommit, GitFile, GitFolder, GitState};
pub use hex::{from_hex, to_hex};
pub use info::Info;
pub use names::{NAME_MAX, check_name, numbered_name};
pub use sync::lock;
pub use text::{cut, to_name, to_shown, with_unseen};
