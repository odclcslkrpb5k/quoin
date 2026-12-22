//! File operations: copy, move, trash, delete, rename. They block, so they belong on a worker
//! thread, never on the one that draws.
//!
//! What they promise:
//! - **Never overwrite without asking.** A new name is made with `O_EXCL` or `RENAME_NOREPLACE`, so
//!   something that appears meanwhile is a conflict, not a silent loss.
//! - **Replacing a file is atomic:** the contents go to a hidden temporary file beside it, are
//!   made durable, and are then renamed over the old one. A copy that fails or is cancelled never
//!   leaves half a file where a good one was.
//! - **Links are copied, moved and deleted as links,** never followed. Deleting walks the tree by
//!   open folders, so a link put there meanwhile can't lead it elsewhere.
//! - **A copy is like `cp -a`:** permissions, owner, times, extended attributes (ACLs too), hard
//!   links within what is copied, and special files. As there, an owner or attribute that can't be
//!   kept is dropped without a word. Sparse files are copied in full.
//! - **A move between disks deletes only what it copied:** when the copy is complete and on the
//!   disk, and only the files that are still as they were when they were listed.
//! - A folder can't be put inside itself, and depth is limited ([`DEPTH_MAX`]).

mod copy;
mod mounts;
mod moving;
mod place;
mod reach;
mod remove;
mod run;
mod single;
mod source;
mod sys;
mod trash;
mod upload;
mod wall_time;

pub use reach::{Reach, Root};
pub use remove::remove_unchanged;
pub use run::{Answer, Hooks, Job, Outcome, Settings, Trial, run};
pub use single::{
    NewItem, create, free_name, info, rename, set_executable, set_executable_each, set_permissions,
    write_whole,
};
pub use source::{Item, Local, Source, SourceFile, list_in_parts};
pub use sys::details;
pub use trash::Home;
pub use upload::{Upload, Written, upload};
pub use wall_time::WallTime;

/// Folders inside each other, at most: a deeper tree fails with a message, instead of running out of
/// stack.
pub const DEPTH_MAX: u32 = 512;
