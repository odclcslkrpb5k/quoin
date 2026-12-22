//! The names of users and groups. `/etc/passwd` and `/etc/group` first, then the `getent` program,
//! which knows whatever else the system is set up to ask. (glibc's own way loads libraries into the
//! process, which a program without shared libraries can't.)

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use base::to_shown;

use crate::{Limits, capture};

/// What asking `getent` may use: a directory server may be far away, or gone.
const ASKING: Limits = Limits { time: Duration::from_secs(3), bytes: 64 << 10 };

/// A user of this machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub name: String,
    pub home: PathBuf,
    pub shell: PathBuf,
}

/// The fields of the line that has `id` as its third. As in glibc, the first one counts.
fn fields_of(table: &[u8], id: u32) -> Option<Vec<&[u8]>> {
    let id = id.to_string();
    let mut lines = table.split(|&byte| byte == b'\n');
    lines.find_map(|line| {
        let fields: Vec<&[u8]> = line.split(|&byte| byte == b':').collect();
        let is_it = fields.get(2).is_some_and(|field| *field == id.as_bytes());
        let has_name = fields.first().is_some_and(|name| !name.is_empty());
        (is_it && has_name).then_some(fields)
    })
}

/// What `take` makes of the entry for `id` in the system's table called `name`.
fn look_up<T>(name: &str, id: u32, take: impl Fn(&[&[u8]]) -> Option<T>) -> Option<T> {
    let file = std::fs::read(format!("/etc/{name}")).unwrap_or_default();
    if let Some(fields) = fields_of(&file, id) {
        return take(&fields);
    }
    let asked = capture(Command::new("getent").arg(name).arg(id.to_string()), ASKING, None).ok()?;
    take(&fields_of(&asked.out, id)?)
}

fn name_in(fields: &[&[u8]]) -> Option<String> {
    fields.first().map(|name| to_shown(name))
}

/// `None` when nobody has this number.
#[must_use]
pub fn user_name(uid: u32) -> Option<String> {
    look_up("passwd", uid, name_in)
}

/// `None` when no group has this number.
#[must_use]
pub fn group_name(gid: u32) -> Option<String> {
    look_up("group", gid, name_in)
}

/// The user's entry, if it is a complete one.
#[must_use]
pub fn account(uid: u32) -> Option<Account> {
    look_up("passwd", uid, |fields| {
        let path = |at: usize| fields.get(at).map(|field| PathBuf::from(OsStr::from_bytes(field)));
        Some(Account { name: name_in(fields)?, home: path(5)?, shell: path(6)? })
    })
}
