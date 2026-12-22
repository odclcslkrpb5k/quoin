//! What the rest of Quoin agrees on: how a failure is told, what is known of a file, and which
//! names it may have. Pure: nothing here asks the system for anything.

mod details;
mod error;
mod names;

pub use details::{Details, Listed, Token, Type};
pub use error::{Error, Kind};
pub use names::{NAME_MAX, check_name, numbered_name};
