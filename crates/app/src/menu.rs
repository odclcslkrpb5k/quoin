//! The context menus, from what `logic` says is in them.

use std::sync::Arc;

use desktop::{App, Applications};
use logic::{
    Config, Host, Item, MenuEntry, MenuOn, Opening, Place, SortBy, ViewKind, common_type,
    menu_entries,
};
use paranoid_ui::{Menu, MenuItem};

use crate::drives::Known;
use crate::editing::Editing;
use crate::message::{Act, Chosen, Message};
use crate::shortcuts::Command;
use crate::window::Showing;

/// What a menu is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum About {
    /// What is selected.
    Items,
    /// The folder that is shown.
    Background,
    /// A folder of the path.
    Path,
}

/// What a menu is made from.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Making<'a> {
    pub(crate) config: &'a Config,
    pub(crate) apps: &'a Applications,
    pub(crate) here: &'a Place,
    pub(crate) showing: Showing,
    /// Applications can show all of these in tabs.
    pub(crate) can_show: bool,
}

/// The application that opens all of these, if opening them is that and nothing else.
fn common_app(apps: &Applications, items: &[Item]) -> Option<Arc<App>> {
    let app_of = |item: &Item| {
        // What is on another machine always opens in its application, and is never run.
        let is_opened = !item.is_folder()
            && (item.place.as_local().is_none() || item.opening() == Opening::WithApplication);
        is_opened.then(|| apps.default_for(&item.type_name)).flatten()
    };
    let first = app_of(items.first()?)?;
    let is_same = |item: &Item| app_of(item).is_some_and(|app| app.id == first.id);
    items.iter().skip(1).all(is_same).then_some(first)
}

impl Making<'_> {
    fn item(&self, items: &Arc<[Item]>, label: &str, act: Act) -> MenuItem<Message> {
        let chosen = Chosen {
            act,
            label: label.to_owned(),
            items: Arc::clone(items),
            here: self.here.clone(),
        };
        MenuItem::new(label, Message::Chosen(Arc::new(chosen)))
    }

    fn open_with(&self, items: &Arc<[Item]>) -> MenuItem<Message> {
        let apps = common_type(items).map(|name| self.apps.recommended_for(name));
        let apps = apps.unwrap_or_default();
        let has_apps = !apps.is_empty();
        let mut menu = Menu::new();
        for app in apps {
            menu = menu.item(self.item(items, &app.name, Act::OpenWith(Arc::clone(&app))));
        }
        if has_apps {
            menu = menu.separator();
        }
        MenuItem::submenu(
            "Open With",
            menu.item(self.item(items, "Other Application…", Act::OtherApplication)),
        )
    }

    fn sort_item(&self, items: &Arc<[Item]>, label: &str, by: SortBy) -> MenuItem<Message> {
        self.item(items, label, Act::SortBy(by)).radio(self.showing.sort_by == by)
    }

    /// The menu for `items`, which is one folder unless they are what is selected.
    pub(crate) fn menu(&self, items: &Arc<[Item]>, about: About) -> Menu<Message> {
        let on = match (about, items.first()) {
            (About::Background, Some(folder)) => MenuOn::Background(folder),
            (About::Path, Some(folder)) => MenuOn::PathBar(folder),
            (About::Items, _) | (_, None) => MenuOn::Items(items),
        };
        let mut menu = Menu::new();
        for entry in menu_entries(self.config, on, self.can_show) {
            let plain = |label: &str, act| self.item(items, label, act);
            let item = match entry {
                MenuEntry::Separator => {
                    menu = menu.separator();
                    continue;
                }
                MenuEntry::Open => {
                    let app = common_app(self.apps, items);
                    let label = app.map(|app| format!("Open With {}", app.name));
                    plain(label.as_deref().unwrap_or("Open"), Act::Open)
                }
                MenuEntry::OpenInTab => {
                    plain("Open in New Tab", Act::OpenInTab).shortcut("Ctrl+Enter")
                }
                MenuEntry::OpenInWindow => plain("Open in New Window", Act::OpenInWindow),
                MenuEntry::OpenWith => self.open_with(items),
                MenuEntry::Run => plain("Execute", Act::Run),
                MenuEntry::RunInTerminal => plain("Execute in Terminal", Act::RunInTerminal),
                MenuEntry::TerminalHere => plain("Open Terminal Here", Act::TerminalHere),
                MenuEntry::Action(action) => {
                    plain(&action.name, Act::Action(Box::new(action.clone())))
                }
                MenuEntry::Cut => plain("Cut", Act::Cut).shortcut("Ctrl+X"),
                MenuEntry::Copy => plain("Copy", Act::Copy).shortcut("Ctrl+C"),
                MenuEntry::CopyPath => plain("Copy Full Path", Act::CopyPath),
                MenuEntry::Paste => plain("Paste", Act::Paste).shortcut("Ctrl+V"),
                MenuEntry::PasteInto => plain("Paste Into Folder", Act::PasteInto),
                MenuEntry::Trash => plain("Move to Trash", Act::Trash).shortcut("Delete"),
                MenuEntry::Delete => plain("Delete", Act::Delete).shortcut("Shift+Delete"),
                MenuEntry::Rename => plain("Rename…", Act::Rename).shortcut("F2"),
                MenuEntry::Executable => plain("Executable", Act::Executable)
                    .check(items.iter().all(Item::is_executable)),
                MenuEntry::Properties => {
                    plain("Properties…", Act::Properties).shortcut("Alt+Enter")
                }
                MenuEntry::CreateFolder => plain("Create Folder…", Act::CreateFolder),
                MenuEntry::CreateFile => plain("Create File…", Act::CreateFile),
                MenuEntry::SortByName => self.sort_item(items, "Sort by Name", SortBy::Name),
                MenuEntry::SortByModified => {
                    self.sort_item(items, "Sort by Date Modified", SortBy::Modified)
                }
                MenuEntry::SortBySize => self.sort_item(items, "Sort by Size", SortBy::Size),
                MenuEntry::ShowHidden => {
                    plain("Show Hidden Files", Act::ToggleHidden).check(self.showing.shows_hidden)
                }
            };
            menu = menu.item(item);
        }
        menu
    }
}

/// What the window's own menu says of it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Main<'a> {
    pub(crate) showing: Showing,
    pub(crate) kind: ViewKind,
    /// There is a closed tab to be had back.
    pub(crate) can_reopen: bool,
    pub(crate) hosts: &'a [Host],
    pub(crate) drives: &'a Known,
    pub(crate) editing: &'a Editing,
}

impl Main<'_> {
    fn network(&self) -> Menu<Message> {
        let item = |host: &Host| MenuItem::new(host.as_str(), Message::Connect(host.clone()));
        if self.hosts.is_empty() {
            let hint = "Type host:folder in the location bar";
            return Menu::new().item(MenuItem::new(hint, Message::Do(Command::Location)));
        }
        self.hosts.iter().map(item).fold(Menu::new(), Menu::item)
    }

    pub(crate) fn menu(&self) -> Menu<Message> {
        let item = |label: &str, command| MenuItem::new(label, Message::Do(command));
        let view = |label: &str, kind| item(label, Command::Show(kind)).radio(self.kind == kind);
        let sort =
            |label: &str, by| item(label, Command::SortBy(by)).radio(self.showing.sort_by == by);
        let full_path = item("Full Path in Title Bar", Command::ToggleFullPath);
        let hidden = item("Show Hidden Files", Command::ToggleHidden).shortcut("Ctrl+H");
        let reopen = item("Reopen Closed Tab", Command::ReopenTab).shortcut("Ctrl+Shift+T");
        Menu::new()
            .item(item("New Tab", Command::NewTab).shortcut("Ctrl+T"))
            .item(item("New Window", Command::NewWindow).shortcut("Ctrl+N"))
            .item(MenuItem::submenu("Devices", self.drives.menu()))
            .item(MenuItem::submenu("Network", self.network()))
            .item(MenuItem::submenu("Files Being Edited", self.editing.menu()))
            .separator()
            .item(view("Icons", ViewKind::Icons).shortcut("Ctrl+1"))
            .item(view("Compact", ViewKind::Compact).shortcut("Ctrl+3"))
            .separator()
            .item(full_path.check(self.showing.has_full_path_in_title))
            .item(hidden.check(self.showing.shows_hidden))
            .separator()
            .item(sort("Sort by Name", SortBy::Name))
            .item(sort("Sort by Date Modified", SortBy::Modified))
            .item(sort("Sort by Size", SortBy::Size))
            .separator()
            .item(item("Open Terminal Here", Command::Terminal).shortcut("F4"))
            .item(item("Open Location…", Command::Location).shortcut("Ctrl+L"))
            .separator()
            .item(item("Close Tab", Command::CloseTab).shortcut("Ctrl+W"))
            .item(reopen.enabled(self.can_reopen))
            .item(item("Close Window", Command::CloseWindow).shortcut("Ctrl+Q"))
    }
}
