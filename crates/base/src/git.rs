//! What git says of files.

use std::ffi::OsString;

/// The state of a file. In order of urgency: a folder shows the most urgent state in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum GitState {
    /// Unchanged, or in no repository.
    #[default]
    None,
    Ignored,
    Untracked,
    /// New, and staged.
    Added,
    /// Its changes are staged.
    Staged,
    /// Some changes are not staged.
    Modified,
    /// Unmerged.
    Conflict,
}

/// A folder's status, if it is in a work tree.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitFolder {
    /// Git failed, or took too long.
    pub error: Option<String>,
    /// For a status bar: "main ↑1 · 3 modified". Known if git answered.
    pub summary: Option<String>,
    pub upstream: Option<String>,
    /// What is in the folder, where its state isn't `others`. In order of the bytes of the names, each
    /// of them once.
    pub names: Vec<(OsString, GitState)>,
    pub others: GitState,
}

/// What git says of one file or folder in a work tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitFile {
    /// Git failed, or took too long.
    Failed(String),
    Known {
        state: GitState,
        /// "main ↑1 ↓2", "detached at 1a2b3c4".
        branch: String,
        /// The last one that changed it.
        commit: Option<GitCommit>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitCommit {
    /// Shortened.
    pub hash: String,
    pub author: String,
    /// Seconds since 1970.
    pub time: i64,
    pub subject: String,
}
