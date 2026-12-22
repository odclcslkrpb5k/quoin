//! Other programs, run to their end: git for a folder's status, and an action's command. Blocking, so
//! they belong on a worker thread.
//!
//! - **Never through a shell:** a program and its arguments, as they are.
//! - **In a process group of its own,** so that one signal ends everything it started. However this
//!   side leaves, nothing goes on running that it waited for.
//! - Nothing to read: standard input is `/dev/null`.

mod capture;
mod command;
mod group;
mod users;

pub use capture::{Limits, Output, capture};
pub use command::run;
pub use users::{Account, account, group_name, user_name};
