//! What every file has.

use std::os::unix::ffi::OsStrExt as _;

use base::{GitFile, GitState, Info, to_name, to_shown};
use logic::Place;

use crate::value::Value;
use crate::{Field, Page, Section};

/// Which bits of a mode say what a file is, and those of a folder.
const KIND: u32 = 0o170_000;
const FOLDER: u32 = 0o040_000;

fn git_state(state: GitState, is_folder: bool) -> &'static str {
    match (state, is_folder) {
        (GitState::None, true) => "No changes",
        (GitState::None, false) => "Unchanged",
        (GitState::Ignored, _) => "Ignored",
        (GitState::Untracked, true) => "Untracked files",
        (GitState::Untracked, false) => "Untracked",
        (GitState::Added, true) => "New files, staged",
        (GitState::Added, false) => "New, staged",
        (GitState::Staged, _) => "Changes staged",
        (GitState::Modified, _) => "Changes not staged",
        (GitState::Conflict, true) => "Conflicts",
        (GitState::Conflict, false) => "Conflict",
    }
}

fn text(label: &'static str, text: impl Into<String>) -> Field {
    Field { label, value: Value::Text(text.into()) }
}

fn time(label: &'static str, ns: i64) -> Field {
    Field { label, value: Value::Time(ns.div_euclid(1_000_000_000)) }
}

/// The general page of the file at `place`, whose type is called `type_name`.
#[must_use]
pub fn general(place: &Place, type_name: &str, info: &Info) -> Section {
    let is_folder = info.mode & KIND == FOLDER && !info.dangling;
    let kind = match (info.dangling, is_folder) {
        (true, _) => "Broken link",
        (false, true) => "Folder",
        (false, false) => type_name,
    };
    let mut fields = vec![
        text("Name", place.shown_name()),
        text("Location", place.parent().to_string()),
        text("Type", kind),
    ];
    if let Some(link) = &info.link {
        fields.push(text("Link target", to_name(link.as_bytes())));
    }
    if !is_folder {
        fields.push(Field { label: "Size", value: Value::Size(info.size) });
    }
    fields.push(time("Modified", info.mtime_ns));
    fields.push(time("Accessed", info.atime_ns));
    fields.push(time("Changed", info.ctime_ns));
    fields.extend(info.btime_ns.map(|ns| time("Created", ns)));
    let account = |label, name: &Option<String>, id| Field {
        label,
        value: Value::Account { name: name.clone(), id },
    };
    fields.push(account("Owner", &info.owner, info.uid));
    fields.push(account("Group", &info.group, info.gid));
    match &info.git {
        None => {}
        Some(GitFile::Failed(why)) => fields.push(text("Git", to_shown(why.as_bytes()))),
        Some(GitFile::Known { state, branch, commit }) => {
            fields.push(text("Git", git_state(*state, is_folder)));
            fields.push(text("Branch", to_name(branch.as_bytes())));
            if let Some(commit) = commit {
                let part = |part: &str| Value::Text(to_shown(part.as_bytes()));
                let parts = vec![
                    part(&commit.hash),
                    Value::Time(commit.time),
                    part(&commit.author),
                    part(&commit.subject),
                ];
                fields.push(Field { label: "Last commit", value: Value::Several(parts) });
            }
        }
    }
    Section { page: Page::General, title: String::new(), fields }
}
