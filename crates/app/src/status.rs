//! What the status line says.

use base::{Error, GitState};
use details::size_text;
use logic::Place;
use view::{FileView, Row, State};

/// What git's state of a file or folder is called.
fn git_name(state: GitState, is_folder: bool) -> Option<&'static str> {
    Some(match (state, is_folder) {
        (GitState::None, _) => return None,
        (GitState::Ignored, _) => "Ignored",
        (GitState::Untracked, true) => "Untracked files",
        (GitState::Untracked, false) => "Untracked",
        (GitState::Added, true) => "New files, staged",
        (GitState::Added, false) => "New, staged",
        (GitState::Staged, _) => "Changes staged",
        (GitState::Modified, _) => "Changes not staged",
        (GitState::Conflict, true) => "Conflicts",
        (GitState::Conflict, false) => "Conflict",
    })
}

fn count(number: usize, one: &str, many: &str) -> String {
    format!("{number} {}", if number == 1 { one } else { many })
}

/// One item alone.
fn about_one(view: &FileView, row: &Row, is_loose: GitState) -> String {
    let mut text = row.shown().into_owned();
    if !row.is_folder() && !row.is_unreadable {
        text = format!("{text}  {}", size_text(row.size));
    }
    let git = &view.git().names;
    let found = git.binary_search_by(|(name, _)| name.as_os_str().cmp(row.name())).ok();
    let state = found.and_then(|at| git.get(at)).map_or(is_loose, |&(_, state)| state);
    if let Some(name) = git_name(state, row.is_folder()) {
        text = format!("{text}  {name}");
    }
    text
}

/// What there is when nothing is selected.
fn about_all(view: &FileView) -> String {
    let folder = view.folder();
    let folders = folder.from(0).filter(|(_, row)| row.is_folder()).count();
    let files = folder.len().saturating_sub(folders);
    let mut parts = Vec::new();
    if folders > 0 {
        parts.push(count(folders, "folder", "folders"));
    }
    if files > 0 {
        parts.push(count(files, "file", "files"));
    }
    if parts.is_empty() {
        let is_loading = *folder.state() == State::Loading;
        return if is_loading { "Loading…" } else { "Empty" }.to_owned();
    }
    parts.join(" · ")
}

/// The status line for what `view` shows of `place`.
pub(crate) fn status(view: &FileView, place: &Place) -> String {
    if !view.search().is_empty() {
        return format!("Find: {}", view.search());
    }
    let folder = view.folder();
    let host = place.host().map(logic::Host::as_str);
    match (folder.state(), host) {
        (State::Failed(errno), _) => {
            return format!("Can't open: {}", Error::from_errno(i32::from(*errno)).text);
        }
        (State::Disconnected { .. }, Some(host)) => {
            return format!("Disconnected from {host}. Reconnecting…");
        }
        (State::Loading, Some(host)) if folder.len_with_hidden() == 0 => {
            return format!("Connecting to {host}…");
        }
        (State::Loading | State::Ready | State::Gone | State::Disconnected { .. }, _) => {}
    }
    let selected = view.selected();
    let mut rows = selected.iter().filter_map(|&handle| folder.get(handle));
    let mut text = match selected.len() {
        0 => about_all(view),
        1 => rows.next().map(|row| about_one(view, row, view.git().others)).unwrap_or_default(),
        many => {
            let files = rows.filter(|row| !row.is_folder());
            let bytes = files.fold(0_u64, |all, row| all.saturating_add(row.size));
            format!("{many} selected  {}", size_text(bytes))
        }
    };
    if let Some(free) = folder.free() {
        text = format!("{text}   {} free", size_text(free));
    }
    text
}
