//! The program: its windows, and what each message does.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt as _;
use std::path::PathBuf;
use std::sync::Arc;

use base::Error;
use client::{FolderNews, LiveFolder, Machines, Met, Starter, State, Task, Tools};
use desktop::{App as Application, Applications, Folders, load_views, save_view};
use logic::{
    Action, Address, Config, Host, Item, Opening, Place, Start, TypeTable, ViewKind, Views,
    ssh_hosts,
};
use paranoid_ui::{
    App, Button, Id, Launch, LaunchToken, Menu, Moment, Program, Rect, TabId, UiError, WindowId,
};
use view::{Folder, Update};

use crate::choosing::Choosing;
use crate::documents::{After, Document, Guest};
use crate::dragging::DragOut;
use crate::drives::Known;
use crate::editing::Editing;
use crate::files::{Clock, Files};
use crate::icons::Icons;
use crate::jobs::{Shown, Work};
use crate::menu::{About, Main, Making};
use crate::message::{Act, Chosen, Happened, Message, News, PathDid, TabDid};
use crate::naming::Naming;
use crate::path_bar::PathBar;
use crate::properties::Properties;
use crate::shortcuts::Command;
use crate::status_line::StatusLine;
use crate::tab_moves::Taken;
use crate::underway::Underway;
use crate::window::{FileWindow, Showing, mode, next_sort};

/// What the program is made of.
#[derive(Debug)]
pub struct Setup {
    pub folders: Folders,
    pub config: Config,
    pub types: Arc<TypeTable>,
    pub icons: Arc<Icons>,
    pub machines: Arc<Machines>,
    pub clock: Clock,
    /// Not the program's own: it goes on when that ends, however it does.
    pub underway: Underway,
    /// The applications that can show files in a tab.
    pub guests: Vec<Arc<Guest>>,
}

#[derive(Debug)]
pub struct Quoin {
    pub(crate) setup: Setup,
    pub(crate) tools: Tools,
    views: Views,
    pub(crate) windows: BTreeMap<WindowId, FileWindow>,
    /// The home folders of other machines, by their names, once they have said.
    homes: BTreeMap<String, Place>,
    /// The windows that ask for a name.
    pub(crate) namings: BTreeMap<WindowId, Naming>,
    pub(crate) properties: BTreeMap<WindowId, Properties>,
    pub(crate) choosings: BTreeMap<WindowId, Choosing>,
    pub(crate) drives: Known,
    pub(crate) editing: Editing,
    /// Drags whose files some program has asked for.
    pub(crate) drags: Vec<DragOut>,
    /// Tabs that were dropped, and whose drags are not over yet.
    pub(crate) taken: Vec<Taken>,
    /// What these jobs fetch, nobody wants any more: the folders to delete then.
    pub(crate) unwanted: BTreeMap<Work, Vec<PathBuf>>,
    pub(crate) jobs: BTreeMap<Work, Shown>,
}

/// What a window shows, for whoever has no eyes: the tests.
#[derive(Clone, Debug)]
pub struct Seen {
    /// The folder of the tab that is shown.
    pub place: Place,
    /// The status line's text.
    pub status: String,
    /// What it says of files of other machines that are open here.
    pub activity: String,
    pub files: Id<Files>,
    pub main_menu: Id<Button<Message>>,
    pub path: Id<PathBar>,
    pub status_line: Id<StatusLine>,
    /// The folders of all tabs, from left to right.
    pub tabs: Vec<Place>,
    /// Which of them is shown.
    pub active: usize,
    /// The same, by its name.
    pub tab: TabId,
    /// The title of the file that is shown in it instead of its folder.
    pub document: Option<String>,
    /// What its tab is called.
    pub tab_title: Option<String>,
    /// What is said above that file.
    pub trouble: Option<String>,
}

/// Which way a tab goes to its next folder.
enum Going {
    /// Somewhere new: back leads here again.
    On,
    /// The history has been seen to.
    Within,
}

impl Quoin {
    #[must_use]
    pub fn new(setup: Setup) -> Self {
        // Without them every folder shows as it does by itself: nothing to stop for.
        let views = load_views(&setup.folders).unwrap_or_default();
        let home =
            fs::Home { folder: setup.folders.home.clone(), data: setup.folders.data.clone() };
        let tools = Tools {
            machines: Arc::clone(&setup.machines),
            settings: fs::Settings { home, trial: fs::Trial::default() },
            cache: setup.folders.cache.clone(),
        };
        Self {
            setup,
            tools,
            views,
            windows: BTreeMap::new(),
            homes: BTreeMap::new(),
            namings: BTreeMap::new(),
            properties: BTreeMap::new(),
            choosings: BTreeMap::new(),
            drives: Known::default(),
            editing: Editing::default(),
            drags: Vec::new(),
            taken: Vec::new(),
            unwanted: BTreeMap::new(),
            jobs: BTreeMap::new(),
        }
    }

    /// Takes what the toolkit doesn't follow by itself from the desktop's settings, now and whenever
    /// they change.
    pub fn follow_desktop(&self, program: &mut Program<Message>) {
        // A desktop that doesn't say: what GTK was told holds.
        if let Some(name) = &program.desktop().icon_theme {
            self.setup.icons.use_theme(name);
        }
        program.on_desktop(Message::DesktopChanged);
    }

    #[must_use]
    pub fn seen(&self, id: WindowId) -> Option<Seen> {
        let window = self.windows.get(&id)?;
        let tab = window.active()?;
        Some(Seen {
            place: tab.place.clone(),
            status: window.said.clone(),
            activity: self.editing.said.clone(),
            files: tab.files,
            path: window.parts.path,
            status_line: window.parts.status,
            main_menu: window.parts.main_menu,
            tabs: window.tabs.iter().map(|tab| tab.place.clone()).collect(),
            active: window.active_at(),
            tab: tab.id,
            document: tab.document.as_ref().map(|document| document.title.clone()),
            tab_title: tab.document.as_ref().map(Document::tab_title),
            trouble: tab.document.as_ref().and_then(Document::trouble),
        })
    }

    /// Opens a window on a folder, with these names selected as soon as they are there.
    ///
    /// # Errors
    /// Those of the toolkit.
    pub fn open(
        &mut self,
        program: &mut Program<Message>,
        place: &Place,
        names: Vec<OsString>,
    ) -> Result<(), UiError> {
        let config = &self.setup.config;
        // A name that is asked for is shown, hidden or not.
        let has_hidden = names.iter().any(|name| name.as_encoded_bytes().starts_with(b"."));
        let showing = Showing {
            sort_by: config.sort_by,
            shows_hidden: config.shows_hidden || has_hidden,
            has_full_path_in_title: config.has_full_path_in_title,
        };
        let Some(id) = self.open_window(program, place, showing)? else { return Ok(()) };
        self.open_tab(program, id, place, names, true, None).map(drop)
    }

    /// Opens a window that has no tab yet: the first is to be on this folder.
    pub(crate) fn open_window(
        &mut self,
        program: &mut Program<Message>,
        place: &Place,
        showing: Showing,
    ) -> Result<Option<WindowId>, UiError> {
        let opened = program.open(showing.window(place), |ui| FileWindow::new(ui, showing))?;
        let Some((id, window)) = opened else { return Ok(None) };
        if let Some(ui) = program.window(id) {
            window.show_activity(ui, &self.editing.said, self.editing.is_passing)?;
        }
        self.windows.insert(id, window);
        self.count_windows();
        Ok(Some(id))
    }

    /// Opens a tab: at place `at` among the others, or behind the one that is shown.
    pub(crate) fn open_tab(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        place: &Place,
        names: Vec<OsString>,
        is_shown: bool,
        at: Option<usize>,
    ) -> Result<Option<TabId>, UiError> {
        let (Some(window), Some(ui)) = (self.windows.get_mut(&id), program.window(id)) else {
            return Ok(None);
        };
        let at = at.unwrap_or_else(|| window.active_at().saturating_add(1));
        let Setup { icons, clock, .. } = &self.setup;
        let tab = window.add_tab(ui, at, place, icons, clock)?;
        if is_shown {
            window.select_tab(ui, tab)?;
        }
        self.visit(program, id, tab, place, names)?;
        Ok(Some(tab))
    }

    /// How a folder is shown: as was chosen for it, else as the settings say, else in Compact.
    fn kind(&self, place: &Place) -> ViewKind {
        self.views.get(place).unwrap_or_else(|| {
            let has_icons = self.setup.config.icon_folders.contains(place);
            if has_icons { ViewKind::Icons } else { ViewKind::Compact }
        })
    }

    /// The home folder of the machine that `place` is on, if it is known.
    fn home_of(&self, place: &Place) -> Option<Place> {
        match place.host() {
            Some(host) => self.homes.get(host.as_str()).cloned(),
            None => Place::here(&self.setup.folders.home),
        }
    }

    /// Has a window say where it is, and what is there.
    pub(crate) fn show_window(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
    ) -> Result<(), UiError> {
        let place = self.windows.get(&id).and_then(FileWindow::active).map(|tab| &tab.place);
        let home = place.and_then(|place| self.home_of(place));
        let (Some(window), Some(ui)) = (self.windows.get_mut(&id), program.window(id)) else {
            return Ok(());
        };
        window.show_places(ui, home.as_ref())?;
        window.show_status(ui)
    }

    /// Shows a folder, and hears of its changes from here on.
    fn visit(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        tab: TabId,
        place: &Place,
        names: Vec<OsString>,
    ) -> Result<(), UiError> {
        let mode = mode(self.kind(place), &self.setup.config);
        let Some(window) = self.windows.get_mut(&id) else { return Ok(()) };
        let (showing, visit) = (window.showing, window.next_visit());
        let Some(tab) = window.tab_mut(tab) else { return Ok(()) };
        // First: two watches of the same folder would be one too many.
        tab.live = None;
        tab.visit = visit;
        tab.moves_to(place);
        tab.awaited.clone_from(&names);
        let side = u16::try_from(mode.icon()).unwrap_or(u16::MAX);
        let proxy = program.proxy();
        let (types, icons) = (Arc::clone(&self.setup.types), Arc::clone(&self.setup.icons));
        let opened = LiveFolder::open(&self.setup.machines, place, move |news| {
            let news = match news {
                FolderNews::Scan(scan) => {
                    let update = Update::new(scan, &types);
                    // So that the first picture of a folder has its icons in it.
                    if let Update::Chunk { is_first: true, rows, .. } = &update {
                        icons.prepare(rows.iter().map(|row| row.type_id), side);
                    }
                    News::Rows(update)
                }
                FolderNews::Git(git) => News::Git(git.unwrap_or_default()),
                FolderNews::Lost(ended) => News::Lost(ended),
            };
            // If the program has ended, nobody wants to know.
            drop(proxy.send(Message::News { window: id, visit, news }));
        });
        match opened {
            Ok(live) => tab.live = Some(live),
            Err(error) => tab.message = Some(error.text),
        }
        let folder = Folder::new(showing.sort_by, showing.shows_hidden);
        let files = tab.files;
        let Some(ui) = program.window(id) else { return Ok(()) };
        ui.update_view(files, |files| {
            files.go(place.clone());
            files.change(|view, now| {
                view.open(folder);
                view.set_mode(mode);
                view.select_names(names, now);
            })
        })?;
        self.mark_edited(program, id)?;
        self.show_window(program, id)
    }

    /// Goes to a folder, unless it is the one that is shown.
    fn go_in(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        tab: TabId,
        place: &Place,
        going: &Going,
    ) -> Result<(), UiError> {
        if self.has_document(id, tab) {
            return self.leave_document(program, id, tab, After::Go(place.clone(), Vec::new()));
        }
        let shown = self.windows.get_mut(&id).and_then(|window| window.tab_mut(tab));
        let Some(shown) = shown.filter(|shown| shown.place != *place) else { return Ok(()) };
        // Coming up out of a folder, that one is where one is.
        let was = &shown.place;
        let names = was.is_child_of(place).then(|| was.name().to_owned());
        if matches!(going, Going::On) {
            shown.history.leave(was.clone());
        }
        self.visit(program, id, tab, place, names.into_iter().collect())
    }

    /// Goes on to a folder, so that one can go back.
    pub(crate) fn go_on(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        place: &Place,
    ) -> Result<(), UiError> {
        self.go(program, id, place, &Going::On)
    }

    /// Goes on to a folder and selects these there as soon as they are there.
    pub(crate) fn go_and_select(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        place: &Place,
        names: Vec<OsString>,
    ) -> Result<(), UiError> {
        match self.windows.get(&id).and_then(FileWindow::active).map(|tab| tab.id) {
            Some(tab) => self.go_and_select_in(program, id, tab, place, names),
            None => Ok(()),
        }
    }

    /// The same in any tab.
    pub(crate) fn go_and_select_in(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        tab: TabId,
        place: &Place,
        names: Vec<OsString>,
    ) -> Result<(), UiError> {
        if self.has_document(id, tab) {
            return self.leave_document(program, id, tab, After::Go(place.clone(), names));
        }
        let shown = self.windows.get_mut(&id).and_then(|window| window.tab_mut(tab));
        let Some(tab) = shown else { return Ok(()) };
        if tab.place != *place {
            tab.history.leave(tab.place.clone());
            let tab = tab.id;
            return self.visit(program, id, tab, place, names);
        }
        let files = tab.files;
        let Some(ui) = program.window(id) else { return Ok(()) };
        ui.update_view(files, |files| files.change(|view, now| view.select_names(names, now)))
    }

    /// Opens a folder in a tab of its own, and shows it.
    pub(crate) fn open_beside(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        place: &Place,
    ) -> Result<(), UiError> {
        self.open_tab(program, id, place, Vec::new(), true, None).map(drop)
    }

    /// Goes on to a folder in any tab.
    pub(crate) fn go_on_in(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        tab: TabId,
        place: &Place,
    ) -> Result<(), UiError> {
        self.go_in(program, id, tab, place, &Going::On)
    }

    /// Goes to a folder in the tab that is shown.
    fn go(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        place: &Place,
        going: &Going,
    ) -> Result<(), UiError> {
        match self.windows.get(&id).and_then(FileWindow::active).map(|tab| tab.id) {
            Some(tab) => self.go_in(program, id, tab, place, going),
            None => Ok(()),
        }
    }

    pub(crate) fn say(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        text: impl Into<String>,
    ) -> Result<(), UiError> {
        let (Some(window), Some(ui)) = (self.windows.get_mut(&id), program.window(id)) else {
            return Ok(());
        };
        if let Some(tab) = window.active_mut() {
            tab.message = Some(text.into());
        }
        window.show_status(ui)
    }

    /// Says what went wrong, if something did.
    fn report(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        what: &str,
        result: Result<(), Error>,
    ) -> Result<(), UiError> {
        match result {
            Ok(()) => Ok(()),
            Err(error) => self.say(program, id, format!("{what}: {}", error.text)),
        }
    }

    fn hear(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        visit: u64,
        news: News,
    ) -> Result<(), UiError> {
        let (Some(window), Some(ui)) = (self.windows.get_mut(&id), program.window(id)) else {
            return Ok(());
        };
        let Some(tab) = window.tabs.iter().find(|tab| tab.visit == visit) else { return Ok(()) };
        ui.update_view(tab.files, |files| files.hear(news).1)?;
        let state = ui.view(tab.files)?.view().folder().state();
        let Some(instead) = tab.instead(state) else { return window.show_status(ui) };
        let (tab, name) = (tab.id, tab.place.name().to_owned());
        self.visit(program, id, tab, &instead, vec![name])
    }

    // ---- places that are typed

    /// Goes to a place that somebody typed.
    fn go_to_address(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        tab: TabId,
        address: Address,
    ) -> Result<(), UiError> {
        let shown = self.windows.get_mut(&id).and_then(|window| window.tab_mut(tab));
        let Some(shown) = shown else { return Ok(()) };
        shown.wanted = None;
        let host = address.host.or_else(|| shown.place.host().cloned());
        let root = match &host {
            Some(host) => Place::there(host, "/".as_ref()),
            None => Place::here("/".as_ref()),
        };
        let start = match address.start {
            Start::Root => root,
            Start::Current => Some(shown.place.clone()),
            Start::Home => root.and_then(|root| self.home_of(&root)),
        };
        if let Some(place) = start.and_then(|start| start.join(&address.path)) {
            return self.go_in(program, id, tab, &place, &Going::On);
        }
        // The home folder of another machine: known once it has answered.
        let Some(host) = host else { return self.say(program, id, "That isn't a place") };
        let connection = match self.setup.machines.connect(&host) {
            Ok(connection) => connection,
            Err(error) => return self.say(program, id, error.text),
        };
        let address = Address { host: Some(host.clone()), ..address };
        if let State::Ready(met) = connection.state()
            && self.meet(&host, &met)
        {
            return self.go_to_address(program, id, tab, address);
        }
        let shown = self.windows.get_mut(&id).and_then(|window| window.tab_mut(tab));
        if let Some(shown) = shown {
            shown.wanted = Some(address);
            shown.message = Some(format!("Connecting to {}…", host.as_str()));
        }
        self.show_window(program, id)
    }

    /// Notes which home folder a machine has. False if it is none.
    fn meet(&mut self, host: &Host, met: &Met) -> bool {
        let home = Place::there(host, &met.hello.home);
        let is_one = home.is_some();
        self.homes.extend(home.map(|home| (host.as_str().to_owned(), home)));
        is_one
    }

    /// Something changed between here and another machine.
    fn machine_changed(
        &mut self,
        program: &mut Program<Message>,
        host: &Host,
        state: &State,
    ) -> Result<(), UiError> {
        let error = match state {
            State::Connecting => return Ok(()),
            State::Ready(met) => {
                (!self.meet(host, met)).then(|| "It has no home folder".to_owned())
            }
            State::Ended(ended) => Some(ended.error.text.clone()),
        };
        let mut wanted = Vec::new();
        for (&id, window) in &mut self.windows {
            for tab in &mut window.tabs {
                let is_it = |address: &mut Address| address.host.as_ref() == Some(host);
                if let Some(address) = tab.wanted.take_if(is_it) {
                    tab.message.clone_from(&error);
                    wanted.push((id, tab.id, address));
                }
            }
        }
        for (id, tab, address) in wanted {
            if error.is_none() {
                self.go_to_address(program, id, tab, address)?;
            }
        }
        // The path starts at the home folder, now that it is known.
        let ids: Vec<WindowId> = self.windows.keys().copied().collect();
        ids.into_iter().try_for_each(|id| self.show_window(program, id))
    }

    fn typed(&mut self, program: &mut Program<Message>, id: WindowId) -> Result<(), UiError> {
        let (Some(window), Some(ui)) = (self.windows.get_mut(&id), program.window(id)) else {
            return Ok(());
        };
        let text = ui.get(window.parts.location)?.text().to_owned();
        window.stop_typing(ui)?;
        let Some(tab) = window.active().map(|tab| tab.id) else { return Ok(()) };
        match Address::parse(OsStr::new(&text)) {
            Some(address) => self.go_to_address(program, id, tab, address),
            None => self.say(program, id, "That isn't a place"),
        }
    }

    /// Goes to the home folder of a machine, or of the one that is being looked at.
    fn go_home(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        host: Option<Host>,
    ) -> Result<(), UiError> {
        let Some(tab) = self.windows.get(&id).and_then(FileWindow::active).map(|tab| tab.id) else {
            return Ok(());
        };
        let address = Address { host, start: Start::Home, path: PathBuf::new() };
        self.go_to_address(program, id, tab, address)
    }

    /// The user did something with the path.
    fn path_did(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        did: PathDid,
    ) -> Result<(), UiError> {
        match did {
            PathDid::Go(place) => {
                self.go(program, id, &place, &Going::On)?;
                match (self.windows.get_mut(&id), program.window(id)) {
                    (Some(window), Some(ui)) => window.stop_typing(ui),
                    _ => Ok(()),
                }
            }
            PathDid::Menu(place, by) => {
                let items: Arc<[Item]> = Arc::new([Item::folder(place, &self.setup.types)]);
                let Some(menu) = self.menu(id, &items, About::Path) else { return Ok(()) };
                match (self.windows.get(&id), program.window(id)) {
                    (Some(window), Some(ui)) => ui.open_menu_by(window.parts.path, Some(by), menu),
                    _ => Ok(()),
                }
            }
        }
    }

    // ---- tabs

    pub(crate) fn tab_did(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        did: TabDid,
    ) -> Result<(), UiError> {
        let (Some(window), Some(ui)) = (self.windows.get_mut(&id), program.window(id)) else {
            return Ok(());
        };
        match did {
            TabDid::Select(tab) => window.select_tab(ui, tab)?,
            TabDid::Move => window.follow_order(ui)?,
            TabDid::Close(tab) if self.has_document(id, tab) => {
                return self.leave_document(program, id, tab, After::Close);
            }
            TabDid::Close(tab) => return self.close_tab(program, id, tab),
        }
        self.show_window(program, id)
    }

    /// Closes a tab that nothing keeps. The last one takes its window along.
    pub(crate) fn close_tab(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        tab: TabId,
    ) -> Result<(), UiError> {
        let (Some(window), Some(ui)) = (self.windows.get_mut(&id), program.window(id)) else {
            return Ok(());
        };
        if !window.remove_tab(ui, tab)? {
            program.close(id);
            return Ok(());
        }
        window.stop_typing(ui)?;
        self.show_window(program, id)
    }

    /// Shows the tab that is `step` further on, if there is one.
    fn next_tab(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        step: isize,
    ) -> Result<(), UiError> {
        let next = self.windows.get(&id).and_then(|window| {
            window.active_at().checked_add_signed(step).and_then(|at| window.tabs.get(at))
        });
        match next.map(|tab| tab.id) {
            Some(tab) => self.tab_did(program, id, TabDid::Select(tab)),
            None => Ok(()),
        }
    }

    /// The tab that was closed last comes back where it was, with where it had been.
    fn reopen_tab(&mut self, program: &mut Program<Message>, id: WindowId) -> Result<(), UiError> {
        let Some(closed) = self.windows.get_mut(&id).and_then(|window| window.closed.pop()) else {
            return Ok(());
        };
        let tab = match closed.document {
            Some((item, guest)) => {
                self.open_document(program, id, &item, guest, closed.at, None)?
            }
            None => {
                self.open_tab(program, id, &closed.place, Vec::new(), false, Some(closed.at))?
            }
        };
        let window = self.windows.get_mut(&id);
        if let Some(tab) = window.and_then(|window| window.tab_mut(tab?)) {
            tab.history = closed.history;
        }
        tab.map_or(Ok(()), |tab| self.tab_did(program, id, TabDid::Select(tab)))
    }

    // ---- how folders are shown

    fn show_as(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        kind: ViewKind,
    ) -> Result<(), UiError> {
        let Some(place) = self.place(id) else { return Ok(()) };
        if self.kind(&place) == kind {
            return Ok(());
        }
        let saved = save_view(&self.setup.folders, &mut self.views, &place, Some(kind));
        let mode = mode(kind, &self.setup.config);
        let window = self.windows.get(&id);
        if let (Some(window), Some(ui)) = (window, program.window(id)) {
            for tab in window.tabs.iter().filter(|tab| tab.place == place) {
                ui.update_view(tab.files, |files| files.change(|view, _| view.set_mode(mode)))?;
            }
        }
        self.report(program, id, "The view can't be remembered", saved)
    }

    fn set_showing(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        change: impl FnOnce(&mut Showing),
    ) -> Result<(), UiError> {
        let Some(window) = self.windows.get_mut(&id) else { return Ok(()) };
        change(&mut window.showing);
        let showing = window.showing;
        let Some(ui) = program.window(id) else { return Ok(()) };
        for tab in &window.tabs {
            ui.update_view(tab.files, |files| {
                files.change(|view, _| {
                    view.set_sort_by(showing.sort_by);
                    view.set_shows_hidden(showing.shows_hidden);
                })
            })?;
        }
        window.parts.show_showing(ui, showing)?;
        self.show_window(program, id)
    }

    // ---- opening

    fn selected(
        &self,
        program: &mut Program<Message>,
        id: WindowId,
    ) -> Result<Arc<[Item]>, UiError> {
        let tab = self.windows.get(&id).and_then(FileWindow::active);
        match (tab, program.window(id)) {
            (Some(tab), Some(ui)) => tab.selected(ui, &self.setup.config, &self.setup.types),
            _ => Ok(Arc::new([])),
        }
    }

    /// The folder that a window shows.
    fn place(&self, id: WindowId) -> Option<Place> {
        self.windows.get(&id)?.active().map(|tab| tab.place.clone())
    }

    /// Does something with what starts programs, all but showing them in front.
    fn with_starter<T>(
        &self,
        apps: &Applications,
        environment: &[(&str, &OsStr)],
        act: impl FnOnce(&Starter<'_>) -> T,
    ) -> T {
        act(&Starter {
            config: &self.setup.config,
            apps,
            ssh: self.setup.machines.ssh(),
            home: &self.setup.folders.home,
            environment,
        })
    }

    /// The applications as they are now: the user may have installed one a moment ago.
    pub(crate) fn applications(&self) -> Applications {
        Applications::load(&self.setup.folders)
    }

    /// Asks for the token that brings an application's window to the front, and then starts it.
    pub(crate) fn launch(
        program: &mut Program<Message>,
        id: WindowId,
        app: Arc<Application>,
        items: Arc<[Item]>,
        copies: Arc<[u64]>,
        moment: Option<Moment>,
    ) {
        let mut launch = Launch::new(&app.name).desktop_file(&app.id).answers(moment);
        if let Some(icon) = &app.icon {
            launch = launch.icon(icon);
        }
        if app.is_announced {
            launch = launch.announced();
        }
        program.launch(launch, move |token| Message::Start {
            window: Some(id),
            token,
            app,
            items,
            copies,
        });
    }

    fn start(
        &mut self,
        program: &mut Program<Message>,
        id: Option<WindowId>,
        token: &LaunchToken,
        app: &Application,
        items: &[Item],
        copies: &[u64],
    ) -> Result<(), UiError> {
        let word = OsStr::new(token.as_str());
        let environment = [("DESKTOP_STARTUP_ID", word), ("XDG_ACTIVATION_TOKEN", word)];
        let apps = self.applications();
        let started = self.with_starter(&apps, &environment, |with| with.open_with(app, items));
        match (&started, &self.editing.edits) {
            (Err(_), _) => token.failed(),
            (Ok(processes), Some(edits)) => {
                // One for each file, or one for all.
                let mut processes = processes.iter().copied();
                let mut last = None;
                for &copy in copies {
                    last = processes.next().or(last);
                    if let Some(process) = last {
                        edits.launched(copy, process);
                    }
                }
            }
            (Ok(_), None) => {}
        }
        let started = started.map(drop);
        match id {
            Some(id) => self.report(program, id, "Couldn't open", started),
            None => Ok(()),
        }
    }

    /// Opens items: one folder here, several in tabs of their own; programs run, and files go
    /// to the application for them.
    fn open_items(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        items: &[Item],
        here: &Place,
    ) -> Result<(), UiError> {
        if let [only] = items
            && only.is_folder()
        {
            return self.go(program, id, &only.place, &Going::On);
        }
        let apps = self.applications();
        let (mut for_apps, mut unknown) = (Vec::new(), Vec::new());
        for item in items {
            let opening = item.opening();
            match opening {
                Opening::Enter => {
                    self.open_tab(program, id, &item.place, Vec::new(), false, None)?;
                }
                Opening::Run | Opening::RunInTerminal => {
                    let is_in_terminal = opening == Opening::RunInTerminal;
                    let run = |with: &Starter<'_>| with.run(item, is_in_terminal, here);
                    let run = self.with_starter(&apps, &[], run);
                    self.report(program, id, &item.shown, run)?;
                }
                // Which one, the user says.
                Opening::WithApplication if apps.default_for(&item.type_name).is_none() => {
                    unknown.push(item.clone());
                }
                Opening::WithApplication => for_apps.push(item.clone()),
            }
        }
        self.open_files(program, id, None, &for_apps)?;
        self.choose_app(program, id, unknown.into())
    }

    // ---- menus

    /// The menu for items in a window.
    fn menu(&self, id: WindowId, items: &Arc<[Item]>, about: About) -> Option<Menu<Message>> {
        let window = self.windows.get(&id)?;
        let apps = self.applications();
        let making = Making {
            config: &self.setup.config,
            apps: &apps,
            here: &window.active()?.place,
            showing: window.showing,
            can_show: items.iter().all(|item| self.guest_for(item).is_some()),
        };
        Some(making.menu(items, about))
    }

    /// Shows the menu for what is selected, or for the folder if nothing is or `about` says so.
    fn show_menu(
        &self,
        program: &mut Program<Message>,
        id: WindowId,
        by: Option<Rect>,
        about: About,
    ) -> Result<(), UiError> {
        let mut items = self.selected(program, id)?;
        let Some(tab) = self.windows.get(&id).and_then(FileWindow::active) else { return Ok(()) };
        let about = if items.is_empty() { About::Background } else { about };
        if about != About::Items {
            items = Arc::new([Item::folder(tab.place.clone(), &self.setup.types)]);
        }
        let menu = self.menu(id, &items, about);
        let (Some(menu), Some(ui)) = (menu, program.window(id)) else { return Ok(()) };
        match by {
            Some(_) => ui.open_menu_by(tab.files, by, menu)?,
            None => ui.open_menu(menu),
        }
        Ok(())
    }

    /// The machines to offer: those of ssh's settings, then those that were connected to.
    fn hosts(&self) -> Vec<Host> {
        // Without the file, or with one that isn't text, there is none to offer.
        let text = std::fs::read_to_string(self.setup.folders.home.join(".ssh/config"));
        let mut hosts = ssh_hosts(&text.unwrap_or_default());
        for name in self.setup.machines.hosts() {
            hosts.extend(Host::new(&name).filter(|host| !hosts.contains(host)));
        }
        hosts
    }

    fn show_main_menu(&self, program: &mut Program<Message>, id: WindowId) -> Result<(), UiError> {
        let (Some(window), Some(ui)) = (self.windows.get(&id), program.window(id)) else {
            return Ok(());
        };
        let Some(tab) = window.active() else { return Ok(()) };
        let main = Main {
            showing: window.showing,
            kind: self.kind(&tab.place),
            can_reopen: !window.closed.is_empty(),
            hosts: &self.hosts(),
            drives: &self.drives,
            editing: &self.editing,
        };
        ui.open_menu_by(window.parts.main_menu, None, main.menu())
    }

    fn chosen(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        chosen: &Chosen,
    ) -> Result<(), UiError> {
        let Chosen { act, label, items, here } = chosen;
        let apps = self.applications();
        let started = match act {
            Act::Open => return self.open_items(program, id, items, here),
            Act::OpenInTab => {
                return self.open_in_tabs(program, id, items);
            }
            Act::OpenInWindow => {
                return items
                    .iter()
                    .try_for_each(|item| self.open(program, &item.place, Vec::new()));
            }
            Act::OpenWith(app) => return self.open_files(program, id, Some(app), items),
            Act::Cut | Act::Copy => return self.copy(program, id, items, *act == Act::Cut),
            Act::CopyPath => return self.copy_paths(program, id, items),
            Act::SortBy(by) => {
                return self.set_showing(program, id, |showing| showing.sort_by = *by);
            }
            Act::ToggleHidden => {
                return self.command(program, id, Command::ToggleHidden);
            }
            Act::Paste => {
                Self::paste(program, id, here);
                return Ok(());
            }
            Act::PasteInto => {
                if let Some(folder) = items.first() {
                    Self::paste(program, id, &folder.place);
                }
                return Ok(());
            }
            Act::Trash => {
                self.trash(program, id, items);
                return Ok(());
            }
            Act::Delete => return Self::ask_to_delete(program, id, items),
            Act::Rename => return self.ask_to_rename(program, id, items),
            Act::Executable => {
                self.toggle_executable(program, id, items);
                return Ok(());
            }
            Act::CreateFile => return self.ask_to_create(program, id, here, fs::NewItem::File),
            Act::CreateFolder => {
                return self.ask_to_create(program, id, here, fs::NewItem::Folder);
            }
            Act::Action(action) if here.host().is_some() => {
                if let Some(task) = run_there(action, items, here) {
                    self.start_job(program, id, task, None);
                }
                return Ok(());
            }
            Act::OtherApplication => return self.choose_app(program, id, Arc::clone(items)),
            Act::Properties => return self.show_properties(program, id, items, here),
            Act::Run | Act::RunInTerminal => self.with_starter(&apps, &[], |with| {
                items.iter().try_for_each(|item| with.run(item, *act == Act::RunInTerminal, here))
            }),
            Act::TerminalHere => self.with_starter(&apps, &[], |with| {
                items.iter().take(1).try_for_each(|item| with.terminal(&item.place))
            }),
            Act::Action(action) => {
                self.with_starter(&apps, &[], |with| with.act(action, items, here))
            }
        };
        self.report(program, id, label, started)
    }

    // ---- everything

    pub(crate) fn command(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        command: Command,
    ) -> Result<(), UiError> {
        if self.document_command(program, id, command)? {
            return Ok(());
        }
        let Some(tab) = self.windows.get_mut(&id).and_then(FileWindow::active_mut) else {
            return Ok(());
        };
        let here = tab.place.clone();
        match command {
            Command::Back => match tab.history.go_back(&here) {
                Some(place) => self.go(program, id, &place, &Going::Within),
                None => Ok(()),
            },
            Command::Forward => match tab.history.go_forward(&here) {
                Some(place) => self.go(program, id, &place, &Going::Within),
                None => Ok(()),
            },
            Command::Up => self.go(program, id, &here.parent(), &Going::On),
            Command::Home => self.go_home(program, id, None),
            Command::HomeHere => match Place::here(&self.setup.folders.home) {
                Some(home) => self.go(program, id, &home, &Going::On),
                None => Ok(()),
            },
            Command::Location => match (self.windows.get_mut(&id), program.window(id)) {
                (Some(window), Some(ui)) => window.start_typing(ui),
                _ => Ok(()),
            },
            Command::ToggleHidden => {
                self.set_showing(program, id, |showing| showing.shows_hidden ^= true)
            }
            Command::ToggleFullPath => {
                self.set_showing(program, id, |showing| showing.has_full_path_in_title ^= true)
            }
            Command::SortBy(by) => self.set_showing(program, id, |showing| showing.sort_by = by),
            Command::NextSort => self.set_showing(program, id, |showing| {
                showing.sort_by = next_sort(showing.sort_by);
            }),
            Command::Terminal => {
                let apps = self.applications();
                let started = self.with_starter(&apps, &[], |with| with.terminal(&here));
                self.report(program, id, "Terminal", started)
            }
            Command::Retry => {
                if let Some(live) = &tab.live {
                    live.retry();
                }
                Ok(())
            }
            Command::LogIn => {
                let Some(host) = here.host() else { return Ok(()) };
                // The next try comes when the window is used again.
                let apps = self.applications();
                let started = self.with_starter(&apps, &[], |with| with.log_in(host));
                self.report(program, id, "Terminal", started)
            }
            Command::NewTab => self.open_tab(program, id, &here, Vec::new(), true, None).map(drop),
            Command::CloseTab => {
                let tab = tab.id;
                self.tab_did(program, id, TabDid::Close(tab))
            }
            Command::ReopenTab => self.reopen_tab(program, id),
            Command::NextTab => self.next_tab(program, id, 1),
            Command::PreviousTab => self.next_tab(program, id, -1),
            Command::NewWindow => self.open(program, &here, Vec::new()),
            Command::CloseWindow => self.close_window(program, id),
            Command::Show(kind) => self.show_as(program, id, kind),
            Command::Paste => {
                Self::paste(program, id, &here);
                Ok(())
            }
            Command::MainMenu => self.show_main_menu(program, id),
            Command::FolderMenu => self.show_menu(program, id, None, About::Background),
            Command::Copy | Command::Cut => {
                let items = self.selected(program, id)?;
                self.copy(program, id, &items, command == Command::Cut)
            }
            Command::Trash => {
                let items = self.selected(program, id)?;
                self.trash(program, id, &items);
                Ok(())
            }
            Command::Delete => {
                let items = self.selected(program, id)?;
                Self::ask_to_delete(program, id, &items)
            }
            Command::Properties => {
                let items = self.selected(program, id)?;
                self.show_properties(program, id, &items, &here)
            }
            Command::OpenInTab => {
                let items = self.selected(program, id)?;
                self.open_in_tabs(program, id, &items)
            }
            Command::Rename => {
                let items = self.selected(program, id)?;
                self.ask_to_rename(program, id, &items)
            }
        }
    }

    fn happened(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        what: Happened,
    ) -> Result<(), UiError> {
        match what {
            Happened::Changed => match (self.windows.get_mut(&id), program.window(id)) {
                (Some(window), Some(ui)) => {
                    if let Some(tab) = window.active_mut() {
                        tab.message = None;
                    }
                    window.show_status(ui)
                }
                _ => Ok(()),
            },
            Happened::Open => {
                let items = self.selected(program, id)?;
                let Some(here) = self.place(id) else { return Ok(()) };
                self.open_items(program, id, &items, &here)
            }
            Happened::Menu(by) => self.show_menu(program, id, by, About::Items),
            Happened::Focused => {
                let (Some(window), Some(ui)) = (self.windows.get_mut(&id), program.window(id))
                else {
                    return Ok(());
                };
                if window.is_typing {
                    window.stop_typing(ui)?;
                }
                if let Some(live) = window.active().and_then(|tab| tab.live.as_ref()) {
                    // The user may have logged in in a terminal, or used git, meanwhile.
                    live.retry();
                    live.ask_git();
                }
                Ok(())
            }
        }
    }

    fn redraw_all(&self, program: &mut Program<Message>) -> Result<(), UiError> {
        for (&id, window) in &self.windows {
            let Some(ui) = program.window(id) else { continue };
            for tab in &window.tabs {
                ui.update_view(tab.files, |files| files.change(|_, _| {}))?;
            }
        }
        Ok(())
    }
}

/// An action's command for items of another machine, as a job there. None if it has none for there.
fn run_there(action: &Action, items: &[Item], here: &Place) -> Option<Task> {
    let path = |place: &Place| PathBuf::from(OsStr::from_bytes(place.path_there()));
    let files: Vec<PathBuf> = items.iter().map(|item| path(&item.place)).collect();
    let commands = action.remote_command.as_ref()?.for_files(&path(here), &files);
    let what = items.iter().map(|item| item.place.clone()).collect();
    Some(Task::Run { folder: here.clone(), what, commands })
}

impl App for Quoin {
    type Message = Message;

    fn update(
        &mut self,
        program: &mut Program<Message>,
        from: Option<WindowId>,
        message: Message,
    ) -> Result<(), UiError> {
        // Those that the user closed, or the window manager.
        self.windows.retain(|&id, _| program.is_open(id));
        self.namings.retain(|&id, _| program.is_open(id));
        self.properties.retain(|&id, _| program.is_open(id));
        self.choosings.retain(|&id, _| program.is_open(id));
        self.cancel_unanswered(program);
        self.count_windows();
        match (message, from) {
            (Message::News { window, visit, news }, _) => self.hear(program, window, visit, news),
            (Message::Embedded { window, tab, news }, _) => {
                self.embed_says(program, window, tab, news)
            }
            (Message::Document { window, tab, did }, _) => {
                self.document_did(program, window, tab, did)
            }
            (Message::DocumentsClosed { window, documents, stays, then }, _) => {
                self.documents_closed(program, window, &documents, stays, then)
            }
            (Message::IconsReady, _) => self.redraw_all(program),
            (Message::DesktopChanged, _) => {
                self.follow_desktop(program);
                self.redraw_all(program)
            }
            (Message::Machine(host, state), _) => self.machine_changed(program, &host, &state),
            (Message::Start { window, token, app, items, copies }, _) => {
                self.start(program, window, &token, &app, &items, &copies)
            }
            (Message::Job(job, report), _) => self.job_says(program, job, &report),
            (Message::Known { window, asked, known }, _) => {
                self.properties_known(program, window, asked, &known)
            }
            (Message::Drives(hand), _) => {
                self.drives.hand = Some(hand);
                Ok(())
            }
            (Message::DriveNews(news), _) => self.drives_say(program, news),
            (Message::DragEnded(dragged, end), id) => self.drag_ended(program, id, &dragged, end),
            (Message::Edit(news), _) => self.edit_news(program, &news),
            (Message::Settle(how, is_shown), id) => self.settle(program, id, how, is_shown),
            (Message::NetworkUp, _) => {
                let tabs = self.windows.values().flat_map(|window| &window.tabs);
                tabs.filter_map(|tab| tab.live.as_ref()).for_each(LiveFolder::retry);
                Ok(())
            }
            (Message::JobIsSlow(job), _) => self.show_job(program, job),
            (Message::CancelJob(job), _) => {
                self.cancel_job(job);
                Ok(())
            }
            (Message::AnswerJob(job, choice), _) => self.answer_job(program, job, choice),
            (Message::Delete { window, what }, _) => {
                self.start_job(program, window, Task::Delete(what.to_vec()), None);
                Ok(())
            }
            (message, Some(id)) => self.window_says(program, id, message),
            // The rest comes from windows alone.
            (_, None) => Ok(()),
        }
    }
}

impl Quoin {
    /// Handles what comes from a window.
    fn window_says(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        message: Message,
    ) -> Result<(), UiError> {
        match message {
            Message::Files(what) => self.happened(program, id, what),
            Message::Path(did) => self.path_did(program, id, did),
            Message::Tab(did) => self.tab_did(program, id, did),
            Message::TabWanted(pulled, wanted) => {
                self.tab_wanted(id, pulled, &wanted);
                Ok(())
            }
            Message::TabDragEnded(pulled, end) => self.tab_drag_ended(program, id, pulled, end),
            Message::TabCame(got, before) => self.tab_came(program, id, &got, before),
            Message::Do(command) => self.command(program, id, command),
            Message::Shortcut(command) => {
                // While a place is typed, Shift+Delete is not for the files that are selected.
                let is_typing = self.windows.get(&id).is_some_and(|window| window.is_typing);
                if is_typing { Ok(()) } else { self.command(program, id, command) }
            }
            Message::Escape => match (self.windows.get_mut(&id), program.window(id)) {
                (Some(window), Some(ui)) if window.is_typing => window.stop_typing(ui),
                _ => Ok(()),
            },
            Message::Typed => self.typed(program, id),
            Message::Connect(host) => self.go_home(program, id, Some(host)),
            Message::Chosen(chosen) => self.chosen(program, id, &chosen),
            Message::Pasted { into, asked, got } => self.pasted(program, id, into, asked, got),
            Message::Moved { what, got } => {
                Self::forget_moved(program, id, &what, &got);
                Ok(())
            }
            Message::Named => self.named(program, id),
            Message::Permit(class, right, on) => self.permit(program, id, class, right, on),
            Message::ApplyPermissions => self.apply_permissions(program, id),
            Message::DragWanted(dragged, wanted) => self.drag_wanted(program, id, &dragged, wanted),
            Message::Dropped(into, got) => self.dropped(program, id, &into, got),
            Message::DropChosen { is_move, what, into } => {
                self.drop_chosen(program, id, is_move, &what, into);
                Ok(())
            }
            Message::ShowEdited(number) => self.show_edited(program, id, number),
            Message::Passed(text) => self.passed(program, &text),
            Message::AppChosen => self.app_chosen(program, id),
            Message::Drive(device, act) => self.drive(program, id, device, act),
            Message::CloseWindow => self.close_window(program, id),
            Message::DriveAnswered(choice) => self.drive_answered(program, id, choice),
            Message::News { .. }
            | Message::Embedded { .. }
            | Message::Document { .. }
            | Message::DocumentsClosed { .. }
            | Message::IconsReady
            | Message::DesktopChanged
            | Message::Machine(..)
            | Message::Start { .. }
            | Message::Job(..)
            | Message::Known { .. }
            | Message::Drives(_)
            | Message::DriveNews(_)
            | Message::NetworkUp
            | Message::Edit(_)
            | Message::DragEnded(..)
            | Message::Settle(..)
            | Message::JobIsSlow(_)
            | Message::CancelJob(_)
            | Message::AnswerJob(..)
            | Message::Delete { .. }
            | Message::Seen => Ok(()),
        }
    }
}
