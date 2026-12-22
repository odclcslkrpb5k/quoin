//! What the user answers.

/// What to do when the name is taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// A file: overwrite it. A folder: merge into it.
    Replace,
    Skip,
    /// The new one gets a free name, "name (1).ext".
    KeepBoth,
    Cancel,
}
