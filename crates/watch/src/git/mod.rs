//! What git says of a folder and of a file, by running the `git` program (never a library, and never
//! more than it has to: it only reads, and takes no locks).
//!
//! It is run only in work trees of the user's own, on disks of this machine: a repository can name
//! programs for git to run, so one on a memory stick, a network drive or in somebody else's folder is
//! left alone.

mod filters;
mod place;
mod run;
mod status;
mod watch;

pub use place::{Place, find, is_refused};
pub use run::Git;
pub use status::Status;
pub use watch::{GitWatch, Poker, watch_git};
