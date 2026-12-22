//! Watching folders: what is in them, what changes there, and what git says of it. Each watch works on
//! a thread of its own and tells what it finds by calling a function there; that function may take
//! its time, and nothing piles up meanwhile. Dropping a watch stops it.

mod folder;
pub mod git;
mod hub;
mod wake;

pub use folder::{FolderWatch, Limits, watch_folder, watch_folder_within};
pub use wake::{Stop, Wake};
