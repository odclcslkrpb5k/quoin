//! What the windows of jobs say.

use std::os::unix::ffi::OsStrExt as _;

use base::{Choice, to_shown};
use client::Task;
use logic::Place;
use proto::Question;

/// What a job does, in a word or two.
pub(crate) fn verb(task: &Task) -> &'static str {
    match task {
        Task::Copy { .. } => "Copying",
        Task::Move { .. } => "Moving",
        Task::Trash(_) => "Moving to Trash",
        Task::Delete(_) => "Deleting",
        Task::Rename { .. } => "Renaming",
        Task::Create { item: fs::NewItem::File, .. } => "Creating File",
        Task::Create { item: fs::NewItem::Folder, .. } => "Creating Folder",
        Task::SetExecutable { .. } | Task::SetPermissions { .. } => "Changing Permissions",
        Task::Fetch(_) => "Downloading",
        Task::Upload { .. } => "Uploading",
        Task::Run { .. } => "Running",
        Task::Save { .. } => "Saving",
    }
}

/// How many things it does that to.
pub(crate) fn count(task: &Task) -> usize {
    match task {
        Task::Copy { what, .. }
        | Task::Move { what, .. }
        | Task::Trash(what)
        | Task::Delete(what)
        | Task::SetExecutable { what, .. }
        | Task::Run { what, .. } => what.len(),
        Task::Fetch(files) => files.len(),
        Task::Rename { .. }
        | Task::Create { .. }
        | Task::SetPermissions { .. }
        | Task::Upload { .. }
        | Task::Save { .. } => 1,
    }
}

/// The folder in which it makes something, to be selected there.
pub(crate) fn into(task: &Task) -> Option<Place> {
    match task {
        Task::Copy { into, .. } | Task::Move { into, .. } | Task::Save { into, .. } => {
            Some(into.clone())
        }
        Task::Rename { what, .. } => Some(what.parent()),
        Task::Create { folder, .. } => Some(folder.clone()),
        Task::Trash(_)
        | Task::Delete(_)
        | Task::SetExecutable { .. }
        | Task::SetPermissions { .. }
        | Task::Fetch(_)
        | Task::Upload { .. }
        | Task::Run { .. } => None,
    }
}

/// A question's window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Asking {
    pub(crate) heading: String,
    pub(crate) text: String,
    /// From left to right, with the letter that Alt goes with.
    pub(crate) buttons: Vec<(&'static str, char, Choice)>,
    /// What Enter does.
    pub(crate) default: Choice,
    /// There may be more like it.
    pub(crate) can_be_for_all: bool,
}

fn name_of(path: &std::path::Path) -> String {
    to_shown(path.file_name().unwrap_or(path.as_os_str()).as_bytes())
}

/// How a job's question is asked. What loses nothing is what Enter does.
pub(crate) fn asking(question: &Question) -> Asking {
    let cancel = ("Cancel", 'c', Choice::Cancel);
    let skip = ("Skip", 's', Choice::Skip);
    let keep_both = ("Keep Both", 'k', Choice::KeepBoth);
    match question {
        Question::Conflict { from, to, to_is_folder } => {
            let kind = if *to_is_folder { "folder" } else { "file" };
            let replace = if *to_is_folder { ("Merge", 'm') } else { ("Replace", 'r') };
            let folder = to_shown(to.parent().unwrap_or(to).as_os_str().as_bytes());
            Asking {
                heading: format!("A {kind} named “{}” already exists", name_of(from)),
                text: format!("in {folder}"),
                buttons: vec![cancel, skip, keep_both, (replace.0, replace.1, Choice::Replace)],
                default: Choice::Skip,
                can_be_for_all: true,
            }
        }
        Question::Failed { path, error } => Asking {
            heading: format!("“{}” failed", name_of(path)),
            text: error.text.clone(),
            buttons: vec![cancel, skip],
            default: Choice::Skip,
            can_be_for_all: false,
        },
        Question::Untrashable(path) => Asking {
            heading: format!("“{}” can't be moved to the trash", name_of(path)),
            text: "Delete it permanently instead?".to_owned(),
            buttons: vec![cancel, skip, ("Delete Permanently", 'd', Choice::Replace)],
            default: Choice::Skip,
            can_be_for_all: false,
        },
        Question::Upload { path, is_linked } => {
            let name = name_of(path);
            let (heading, text) = if *is_linked {
                (
                    format!("“{name}” has other names (hard links) on the other machine"),
                    "Replacing it with your version separates it from them. Keep Both saves yours \
                     beside it instead.",
                )
            } else {
                (
                    format!("“{name}” changed on the other machine since you opened it"),
                    "Replace it with your version, or Keep Both: yours is saved beside it under a \
                     new name.",
                )
            };
            let replace = ("Replace", 'r', Choice::Replace);
            Asking {
                heading,
                text: text.to_owned(),
                buttons: vec![("Don't Upload", 'n', Choice::Skip), keep_both, replace],
                default: Choice::KeepBoth,
                can_be_for_all: false,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use base::Error;

    use super::*;

    #[test]
    fn enter_never_loses_anything() {
        let questions = [
            Question::Conflict { from: "/a/x".into(), to: "/b/x".into(), to_is_folder: false },
            Question::Conflict { from: "/a/x".into(), to: "/b/x".into(), to_is_folder: true },
            Question::Failed { path: "/a/x".into(), error: Error::from_errno(5) },
            Question::Untrashable("/a/x".into()),
            Question::Upload { path: "/a/x".into(), is_linked: false },
            Question::Upload { path: "/a/x".into(), is_linked: true },
        ];
        for question in questions {
            let asking = asking(&question);
            assert_ne!(asking.default, Choice::Replace, "{question:?}");
            let has_it = asking.buttons.iter().any(|&(_, _, choice)| choice == asking.default);
            assert!(has_it, "{question:?}");
            // No two buttons have the same letter.
            let mut letters: Vec<char> = asking.buttons.iter().map(|&(_, key, _)| key).collect();
            letters.sort_unstable();
            letters.dedup();
            assert_eq!(letters.len(), asking.buttons.len(), "{question:?}");
        }
    }
}
