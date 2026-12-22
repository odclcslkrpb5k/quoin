//! What Properties shows of a file.

use std::ffi::OsString;

use crate::GitFile;

/// What Properties shows. For a link, everything but `link` is of what it leads to, unless it leads
/// nowhere: a link's own permissions mean nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Info {
    /// What a link says; `None` if it isn't one.
    pub link: Option<OsString>,
    /// It is a link to something that can't be read.
    pub dangling: bool,
    pub mode: u32,
    pub size: u64,
    pub uid: u32,
    pub gid: u32,
    /// Their names, where the system knows them.
    pub owner: Option<String>,
    pub group: Option<String>,
    pub atime_ns: i64,
    pub mtime_ns: i64,
    pub ctime_ns: i64,
    /// When it was made, where the filesystem knows.
    pub btime_ns: Option<i64>,
    /// `None` outside of a work tree.
    pub git: Option<GitFile>,
}
