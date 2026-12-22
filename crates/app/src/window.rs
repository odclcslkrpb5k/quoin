//! One window on a folder.

use std::ffi::OsString;
use std::sync::Arc;

use base::Entry;
use client::LiveFolder;
use logic::{Config, Item, Place, SortBy, TypeTable, ViewKind};
use paranoid_ui::{
    Button, Id, Key, Label, Modifiers, MouseButton, Row, Size, Toggle, Ui, UiError, Window,
};
use view::{Folder, Mode, Row as FileRow, State};

use crate::files::{Clock, Files};
use crate::history::History;
use crate::icons::Icons;
use crate::message::Message;
use crate::shortcuts::{Command, shortcut};
use crate::status::status;

/// How large a window opens, as the C version's does.
const SIZE: Size = Size::new(700, 440);
/// The least room for files.
const FILES_MIN: Size = Size::new(200, 100);
/// The most room that git's summary asks for.
const GIT_WIDTH: u16 = 300;

/// The widgets that change.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Parts {
    pub(crate) files: Id<Files>,
    status: Id<Label>,
    git: Id<Label>,
    sort: Id<Button<Message>>,
    hidden: Id<Toggle<Message>>,
}

/// How a window shows folders.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Showing {
    pub(crate) sort_by: SortBy,
    pub(crate) shows_hidden: bool,
}

#[derive(Debug)]
pub(crate) struct FileWindow {
    pub(crate) parts: Parts,
    pub(crate) place: Place,
    pub(crate) history: History,
    pub(crate) showing: Showing,
    pub(crate) live: Option<LiveFolder>,
    /// Counts the folders that were shown here: news of an earlier one is old.
    pub(crate) visit: u64,
    /// Something to say, until something else is selected.
    pub(crate) message: Option<String>,
    /// Selected once they are there; kept, as a folder that is gone has its parent shown instead.
    pub(crate) awaited: Vec<OsString>,
    /// What the status line says.
    pub(crate) said: String,
}

/// What the button that changes the order is called, and says of itself.
fn sort_texts(by: SortBy) -> (&'static str, &'static str) {
    match by {
        SortBy::Name => ("↑Name", "Sorted by name. Click to sort by date modified."),
        SortBy::Modified => {
            ("↓Modified", "Sorted by date modified, newest first. Click to sort by size.")
        }
        SortBy::Size => ("↓Size", "Sorted by size, largest first. Click to sort by name."),
    }
}

pub(crate) fn next_sort(by: SortBy) -> SortBy {
    match by {
        SortBy::Name => SortBy::Modified,
        SortBy::Modified => SortBy::Size,
        SortBy::Size => SortBy::Name,
    }
}

pub(crate) fn mode(kind: ViewKind, config: &Config) -> Mode {
    match kind {
        ViewKind::Compact => Mode::Compact,
        ViewKind::Icons => Mode::Icons(config.icon_size),
    }
}

/// The window itself, before anything is in it.
pub(crate) fn new_window(place: &Place, config: &Config) -> Window<Message> {
    Window::new(title(place, config)).size(SIZE)
}

pub(crate) fn title(place: &Place, config: &Config) -> String {
    if config.has_full_path_in_title { place.to_string() } else { place.shown_name() }
}

/// Puts the widgets of a window together.
pub(crate) fn build(
    ui: &mut Ui<Message>,
    showing: Showing,
    icons: &Arc<Icons>,
    clock: &Clock,
) -> Result<Parts, UiError> {
    let root = ui.root();
    let folder = Folder::new(showing.sort_by, showing.shows_hidden);
    let files = Files::new(folder, Mode::Compact, Arc::clone(icons), clock.clone());
    let files = ui.add_view(root, files, FILES_MIN)?;
    let line = ui.add(root, Row::new())?;
    let status = ui.add_expanding(line, Label::default().shortened(0))?;
    let git = ui.add(line, Label::default().shortened(GIT_WIDTH))?;
    let sort = ui.add(line, Button::new("", Message::Do(Command::NextSort)))?;
    let hidden = Toggle::button(".*").on_change(|_| Message::Do(Command::ToggleHidden));
    let hidden = ui.add(line, hidden)?;
    ui.set_tip(hidden, "Show hidden files (Ctrl+H)")?;
    ui.set_visible(git, false)?;
    ui.on_key(|key: Key, held: Modifiers| shortcut(key, held).map(Message::Do));
    ui.on_button(|button| match button {
        MouseButton::Back => Some(Message::Do(Command::Back)),
        MouseButton::Forward => Some(Message::Do(Command::Forward)),
        MouseButton::Left | MouseButton::Middle | MouseButton::Right => None,
    });
    ui.focus(files)?;
    let parts = Parts { files, status, git, sort, hidden };
    parts.show_showing(ui, showing)?;
    Ok(parts)
}

impl Parts {
    /// Has the buttons of the status line say what holds.
    pub(crate) fn show_showing(
        &self,
        ui: &mut Ui<Message>,
        showing: Showing,
    ) -> Result<(), UiError> {
        let (label, tip) = sort_texts(showing.sort_by);
        ui.set_text(self.sort, label)?;
        ui.set_tip(self.sort, tip)?;
        ui.set_on(self.hidden, showing.shows_hidden)
    }
}

impl FileWindow {
    /// Has the status line say what holds.
    pub(crate) fn show_status(&mut self, ui: &mut Ui<Message>) -> Result<(), UiError> {
        let view = ui.view(self.parts.files)?.view();
        let text = self.message.clone().unwrap_or_else(|| status(view, &self.place));
        let git = view.git();
        let summary = git.error.clone().or_else(|| git.summary.clone());
        let tip = match (&git.error, &git.upstream) {
            (Some(_), _) => "Git couldn't show this folder's status".to_owned(),
            (None, Some(upstream)) => {
                format!("Git: the branch and its changes, compared with {upstream}")
            }
            (None, None) => "Git: the branch and its changes".to_owned(),
        };
        ui.set_text(self.parts.status, &text)?;
        self.said = text;
        ui.set_visible(self.parts.git, summary.is_some())?;
        ui.set_text(self.parts.git, &summary.unwrap_or_default())?;
        ui.set_tip(self.parts.git, tip)
    }

    /// What is selected, as it is now: safe to keep while the folder changes.
    pub(crate) fn selected(
        &self,
        ui: &Ui<Message>,
        config: &Config,
        types: &TypeTable,
    ) -> Result<Arc<[Item]>, UiError> {
        let view = ui.view(self.parts.files)?.view();
        let rows = view.selected().into_iter().filter_map(|handle| view.folder().get(handle));
        let item = |row: &FileRow| {
            let entry = Entry {
                name: row.name().to_owned(),
                kind: row.kind,
                is_link: row.is_link,
                is_unreadable: row.is_unreadable,
                is_executable: row.is_executable,
                size: row.size,
                mtime_ns: row.mtime_ns,
            };
            // Only a name that isn't one has none, and the folder's watcher lets none through.
            Item::new(config, types, &self.place, &entry).ok()
        };
        Ok(rows.filter_map(item).collect())
    }

    /// The folder to show instead, if this one is gone: the one it was in.
    pub(crate) fn instead(&self, state: &State) -> Option<Place> {
        /// "No such file or directory".
        const MISSING: u16 = 2;
        /// "Not a directory".
        const NO_FOLDER: u16 = 20;
        let is_gone = match state {
            State::Gone => true,
            State::Failed(errno) => [MISSING, NO_FOLDER].contains(errno),
            State::Loading | State::Ready | State::Disconnected { .. } => false,
        };
        (is_gone && !self.place.is_root()).then(|| self.place.parent())
    }
}
