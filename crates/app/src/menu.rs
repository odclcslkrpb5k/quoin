//! The context menus, from what `logic` says is in them.

use std::sync::Arc;

use desktop::{App, Applications};
use logic::{Config, Item, MenuEntry, MenuOn, Opening, Place, SortBy, common_type, menu_entries};
use paranoid_ui::{Menu, MenuItem};

use crate::message::{Act, Chosen, Message};

/// What a menu is made from.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Making<'a> {
    pub(crate) config: &'a Config,
    pub(crate) apps: &'a Applications,
    pub(crate) here: &'a Place,
    pub(crate) sort_by: SortBy,
    pub(crate) shows_hidden: bool,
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
        let is_enabled = act != Act::Later;
        let chosen = Chosen {
            act,
            label: label.to_owned(),
            items: Arc::clone(items),
            here: self.here.clone(),
        };
        MenuItem::new(label, Message::Chosen(Arc::new(chosen))).enabled(is_enabled)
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
            menu.item(self.item(items, "Other Application…", Act::Later)),
        )
    }

    fn sort_item(&self, items: &Arc<[Item]>, label: &str, by: SortBy) -> MenuItem<Message> {
        self.item(items, label, Act::SortBy(by)).radio(self.sort_by == by)
    }

    /// The menu for `items`, or for the folder that is shown if there are none.
    pub(crate) fn menu(&self, items: &Arc<[Item]>, is_background: bool) -> Menu<Message> {
        let on = match items.first() {
            Some(folder) if is_background => MenuOn::Background(folder),
            _ => MenuOn::Items(items),
        };
        let mut menu = Menu::new();
        for entry in menu_entries(self.config, on) {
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
                MenuEntry::OpenInTab => plain("Open in New Tab", Act::Later),
                MenuEntry::OpenInWindow => plain("Open in New Window", Act::OpenInWindow),
                MenuEntry::OpenWith => self.open_with(items),
                MenuEntry::Run => plain("Execute", Act::Run),
                MenuEntry::RunInTerminal => plain("Execute in Terminal", Act::RunInTerminal),
                MenuEntry::TerminalHere => plain("Open Terminal Here", Act::TerminalHere),
                MenuEntry::Action(action) => {
                    // There, it is a job.
                    let is_here = self.here.as_local().is_some();
                    let act = Act::Action(Box::new(action.clone()));
                    plain(&action.name, if is_here { act } else { Act::Later })
                }
                MenuEntry::Cut => plain("Cut", Act::Cut).shortcut("Ctrl+X"),
                MenuEntry::Copy => plain("Copy", Act::Copy).shortcut("Ctrl+C"),
                MenuEntry::CopyPath => plain("Copy Full Path", Act::CopyPath),
                MenuEntry::Paste => plain("Paste", Act::Later),
                MenuEntry::PasteInto => plain("Paste Into Folder", Act::Later),
                MenuEntry::Trash => plain("Move to Trash", Act::Later),
                MenuEntry::Delete => plain("Delete", Act::Later),
                MenuEntry::Rename => plain("Rename…", Act::Later),
                MenuEntry::Executable => {
                    plain("Executable", Act::Later).check(items.iter().all(Item::is_executable))
                }
                MenuEntry::Properties => plain("Properties…", Act::Later),
                MenuEntry::CreateFolder => plain("Create Folder…", Act::Later),
                MenuEntry::CreateFile => plain("Create File…", Act::Later),
                MenuEntry::SortByName => self.sort_item(items, "Sort by Name", SortBy::Name),
                MenuEntry::SortByModified => {
                    self.sort_item(items, "Sort by Date Modified", SortBy::Modified)
                }
                MenuEntry::SortBySize => self.sort_item(items, "Sort by Size", SortBy::Size),
                MenuEntry::ShowHidden => {
                    plain("Show Hidden Files", Act::ToggleHidden).check(self.shows_hidden)
                }
            };
            menu = menu.item(item);
        }
        menu
    }
}
