//! `quoin --select PATH...`: which folders to open, and what to select in each.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;

use base::to_shown;

use crate::place::Place;
use crate::uri::from_file_uri;

/// One window: a folder, and what to select in it, in the order given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Select {
    pub folder: Place,
    pub names: Vec<OsString>,
}

fn one(arg: &OsStr, current: &Place, machine: &str) -> Result<Place, String> {
    let bytes = arg.as_bytes();
    if bytes.is_empty() {
        return Err("an empty path".to_owned());
    }
    let place = if bytes.starts_with(b"file:") {
        from_file_uri(bytes)
            .filter(|(host, _)| {
                [&b""[..], b"localhost", machine.as_bytes()]
                    .iter()
                    .any(|here| host.eq_ignore_ascii_case(here))
            })
            .and_then(|(_, path)| Place::here(&path))
    } else {
        current.join(Path::new(arg))
    };
    place.ok_or_else(|| format!("not a file on this machine: {}", to_shown(bytes)))
}

/// The arguments: paths, from `current` if they are relative, or `file:` URIs that name no
/// machine or this one (`machine`). Repeats are left out; "/" is opened with nothing selected.
///
/// # Errors
/// Says which one isn't a file here.
pub fn parse_selects(
    args: &[OsString],
    current: &Place,
    machine: &str,
) -> Result<Vec<Select>, String> {
    let mut all: Vec<Select> = Vec::new();
    for arg in args {
        let place = one(arg, current, machine)?;
        let folder = place.parent();
        let name = (!place.is_root()).then(|| place.name().to_owned());
        match all.iter_mut().find(|select| select.folder == folder) {
            Some(select) => {
                select.names.extend(name.filter(|name| !select.names.contains(name)));
            }
            None => all.push(Select { folder, names: name.into_iter().collect() }),
        }
    }
    Ok(all)
}
