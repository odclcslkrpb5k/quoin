//! What the context menus offer.

use crate::config::{Action, Config};
use crate::item::Item;

/// A line of a menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuEntry<'a> {
    Separator,
    Open,
    /// Each in a tab of its own: folders, or files that an application shows there.
    OpenInTab,
    /// Folders, each in a window of its own.
    OpenInWindow,
    /// Files: a menu of the applications for them.
    OpenWith,
    Run,
    RunInTerminal,
    TerminalHere,
    /// One of the user's own.
    Action(&'a Action),
    Cut,
    Copy,
    /// The full paths as text, one in each line.
    CopyPath,
    /// Into the folder being shown.
    Paste,
    /// Into the one that is selected.
    PasteInto,
    Trash,
    Delete,
    Rename,
    /// Checked when everybody selected may be run.
    Executable,
    Properties,
    CreateFolder,
    CreateFile,
    SortByName,
    SortByModified,
    SortBySize,
    ShowHidden,
}

impl MenuEntry<'_> {
    /// Can it be done to what is on another machine? The menus and the shortcuts both ask here.
    /// Nothing from there ever runs here; an action does if it has a command for there.
    #[must_use]
    pub fn works_elsewhere(&self) -> bool {
        match self {
            Self::Run | Self::RunInTerminal => false,
            Self::Action(action) => action.remote_command.is_some(),
            Self::Separator
            | Self::Open
            | Self::OpenInTab
            | Self::OpenInWindow
            | Self::OpenWith
            | Self::TerminalHere
            | Self::Cut
            | Self::Copy
            | Self::CopyPath
            | Self::Paste
            | Self::PasteInto
            | Self::Trash
            | Self::Delete
            | Self::Rename
            | Self::Executable
            | Self::Properties
            | Self::CreateFolder
            | Self::CreateFile
            | Self::SortByName
            | Self::SortByModified
            | Self::SortBySize
            | Self::ShowHidden => true,
        }
    }
}

/// What a menu is opened on.
#[derive(Clone, Copy, Debug)]
pub enum MenuOn<'a> {
    /// What is selected.
    Items(&'a [Item]),
    /// The empty space in this folder.
    Background(&'a Item),
    /// This folder's button in the path bar. The window is in it, so nothing there moves,
    /// renames or deletes it.
    PathBar(&'a Item),
}

impl<'a> MenuOn<'a> {
    fn items(self) -> &'a [Item] {
        match self {
            Self::Items(items) => items,
            Self::Background(item) | Self::PathBar(item) => std::slice::from_ref(item),
        }
    }
}

fn is_offered(action: &Action, items: &[Item]) -> bool {
    let fits = |item: &Item| {
        if item.is_folder() { action.is_for_folders() } else { action.is_for_type(&item.type_name) }
    };
    !items.is_empty() && items.iter().all(fits)
}

fn on_items<'a>(items: &[Item], can_show: bool) -> Vec<MenuEntry<'a>> {
    use MenuEntry as E;
    let has = |is: fn(&Item) -> bool| !items.is_empty() && items.iter().all(is);
    let only = if let [only] = items { Some(only) } else { None };
    let mut out = vec![E::Open];
    if has(Item::is_folder) {
        out.extend([E::OpenInTab, E::OpenInWindow]);
    }
    if has(|item| !item.is_folder()) {
        out.extend(can_show.then_some(E::OpenInTab));
        out.push(E::OpenWith);
    }
    if only.is_some_and(Item::can_run) {
        out.extend([E::Run, E::RunInTerminal]);
    }
    if only.is_some_and(Item::is_folder) {
        out.push(E::TerminalHere);
    }
    out.extend([E::Separator, E::Cut, E::Copy]);
    if only.is_some_and(Item::is_folder) {
        out.push(E::PasteInto);
    }
    out.extend([E::CopyPath, E::Separator, E::Trash, E::Delete]);
    if only.is_some() {
        out.push(E::Rename);
    }
    if has(Item::is_file) {
        out.extend([E::Separator, E::Executable]);
    }
    out
}

/// The menu's lines, in order. `can_show` says that there are applications which show all of these
/// files in tabs. A separator is never the first, the last or next to another.
#[must_use]
pub fn menu_entries<'a>(config: &'a Config, on: MenuOn<'_>, can_show: bool) -> Vec<MenuEntry<'a>> {
    use MenuEntry as E;
    let items = on.items();
    let mut all = match on {
        MenuOn::Items(items) => on_items(items, can_show),
        MenuOn::Background(_) => vec![
            E::CreateFolder,
            E::CreateFile,
            E::Separator,
            E::Paste,
            E::CopyPath,
            E::Separator,
            E::TerminalHere,
        ],
        MenuOn::PathBar(_) => vec![
            E::Open,
            E::OpenInTab,
            E::OpenInWindow,
            E::TerminalHere,
            E::Separator,
            E::Copy,
            E::PasteInto,
            E::CopyPath,
        ],
    };
    all.push(E::Separator);
    all.extend(config.actions.iter().filter(|action| is_offered(action, items)).map(E::Action));
    if matches!(on, MenuOn::Background(_)) {
        all.extend([E::Separator, E::SortByName, E::SortByModified, E::SortBySize]);
        all.extend([E::Separator, E::ShowHidden]);
    }
    if items.len() == 1 {
        all.extend([E::Separator, E::Properties]);
    }

    let is_elsewhere = items.iter().any(|item| item.place.as_local().is_none());
    let mut out: Vec<MenuEntry<'a>> = Vec::with_capacity(all.len());
    for entry in all {
        let is_double =
            entry == E::Separator && out.last().is_none_or(|last| *last == E::Separator);
        if !is_double && (!is_elsewhere || entry.works_elsewhere()) {
            out.push(entry);
        }
    }
    if out.last() == Some(&E::Separator) {
        out.pop();
    }
    out
}

/// The type that all of them have, for the applications that open it. None if they differ or a
/// folder is among them.
#[must_use]
pub fn common_type(items: &[Item]) -> Option<&str> {
    let first = &items.first()?.type_name;
    items.iter().all(|item| !item.is_folder() && item.type_name == *first).then_some(first)
}
