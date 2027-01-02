//! One window: its tabs, each on a folder, and what is around them.

use std::ffi::OsString;
use std::sync::Arc;

use base::Entry;
use client::LiveFolder;
use logic::{Address, Config, Item, MovedTab, Place, SortBy, TypeTable, ViewKind};
use paranoid_ui::{
    Button, Column, Entry as Field, Icon, Id, Installed as EmbedApp, Key, Label, Modifiers,
    MouseButton, Row, Size, TabBar, TabId, Toggle, Ui, UiError, Window,
};
use view::{Folder, Mode, Row as FileRow, State};

use crate::documents::Document;
use crate::files::{Clock, Files};
use crate::history::History;
use crate::icons::Icons;
use crate::message::{Message, TabDid};
use crate::path_bar::{PathBar, crumbs, path_bar};
use crate::shortcuts::{Command, shortcut};
use crate::status::status;
use crate::status_line::StatusLine;
use crate::tab_moves::{accept, pull};

/// How large a window opens, as the C version's does.
const SIZE: Size = Size::new(700, 440);
/// The least room for files.
const FILES_MIN: Size = Size::new(200, 100);
/// The least room for the folders that lead here: one button, shortened. It is as high as those
/// beside it.
const PATH_MIN: Size = Size::new(100, 1);
/// Between the window's edge and what is in it. The toolkit's 10 is for dialogs: here it is room that files
/// could have, and the C version has 7 at the top and less below.
const MARGIN: u8 = 4;
/// Between the tools, the files and the status line, as in the C version.
const SPACING: u16 = 4;
/// The least room for the status line. Its height is its own to say.
const STATUS_MIN: Size = Size::new(100, 1);
/// How many closed tabs can be had back.
const CLOSED_MAX: usize = 25;

/// The widgets of a window.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Parts {
    pub(crate) bar: Id<TabBar<Message>>,
    pub(crate) main_menu: Id<Button<Message>>,
    pub(crate) path: Id<PathBar>,
    /// To type a place in, instead of the path.
    pub(crate) location: Id<Field<Message>>,
    /// The tabs' pages are in it.
    pages: Id<Column>,
    pub(crate) status: Id<StatusLine>,
    /// The row that it is in, and the buttons beside it.
    status_row: Id<Row>,
    sort: Id<Button<Message>>,
    hidden: Id<Toggle<Message>>,
}

/// How a window shows folders, in all its tabs.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Showing {
    pub(crate) sort_by: SortBy,
    pub(crate) shows_hidden: bool,
    pub(crate) has_full_path_in_title: bool,
}

/// Says above the files that their machine can't be reached.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Trouble {
    row: Id<Row>,
    why: Id<Label>,
    log_in: Id<Button<Message>>,
}

impl Trouble {
    fn build(ui: &mut Ui<Message>, page: Id<Column>) -> Result<Self, UiError> {
        let row = ui.add(page, Row::new())?;
        let why = ui.add_expanding(row, Label::default().bold().shortened(0))?;
        let log_in = Button::new("Log in in a terminal", Message::Do(Command::LogIn));
        let log_in = ui.add(row, log_in.letter('l'))?;
        ui.add(row, Button::new("Retry", Message::Do(Command::Retry)).letter('r'))?;
        ui.set_visible(row, false)?;
        Ok(Self { row, why, log_in })
    }

    fn show(self, ui: &mut Ui<Message>, place: &Place, state: &State) -> Result<(), UiError> {
        let State::Disconnected { why, needs_login } = state else {
            return ui.set_visible(self.row, false);
        };
        let host = place.host().map(logic::Host::as_str).unwrap_or_default();
        let text = format!("Can't reach {host}: {why}");
        ui.set_text(self.why, &text)?;
        ui.set_tip(self.why, text)?;
        ui.set_visible(self.log_in, *needs_login)?;
        ui.set_visible(self.row, true)
    }
}

/// One tab.
#[derive(Debug)]
pub(crate) struct Tab {
    pub(crate) id: TabId,
    pub(crate) page: Id<Column>,
    trouble: Trouble,
    pub(crate) files: Id<Files>,
    pub(crate) place: Place,
    /// The deepest folder that it was in: the path goes on to there after going up.
    deep: Place,
    pub(crate) history: History,
    pub(crate) live: Option<LiveFolder>,
    /// Which of the window's visits this is: news of an earlier one is old.
    pub(crate) visit: u64,
    /// Something to say, until something else is selected.
    pub(crate) message: Option<String>,
    /// Selected once they are there; kept, as a folder that is gone has its parent shown instead.
    pub(crate) awaited: Vec<OsString>,
    /// Where it goes once the machine has said which its home folder is.
    pub(crate) wanted: Option<Address>,
    /// A file that is shown instead of the folder.
    pub(crate) document: Option<Document>,
}

/// A tab that was closed, to be had back.
#[derive(Debug)]
pub(crate) struct Closed {
    pub(crate) place: Place,
    pub(crate) history: History,
    /// The file that it showed, and what showed it.
    pub(crate) document: Option<(Item, EmbedApp)>,
    /// Where it was among the others.
    pub(crate) at: usize,
}

#[derive(Debug)]
pub(crate) struct FileWindow {
    pub(crate) parts: Parts,
    pub(crate) showing: Showing,
    /// From left to right.
    pub(crate) tabs: Vec<Tab>,
    /// The one that is shown.
    active: Option<TabId>,
    /// The last one closed is last.
    pub(crate) closed: Vec<Closed>,
    visits: u64,
    /// A place is being typed: what looks like a shortcut is not for the files.
    pub(crate) is_typing: bool,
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

impl Showing {
    fn title(self, place: &Place) -> String {
        if self.has_full_path_in_title { place.to_string() } else { place.shown_name() }
    }

    /// The window itself, before anything is in it.
    pub(crate) fn window(self, place: &Place) -> Window<Message> {
        // Said when it has gone, so that what depends on a window's being there is done.
        Window::new(self.title(place))
            .size(SIZE)
            .on_closed(Message::Seen)
            .on_close(Message::CloseWindow)
    }
}

/// Puts the widgets of a window together.
fn build(ui: &mut Ui<Message>, showing: Showing) -> Result<Parts, UiError> {
    ui.set_margin(MARGIN);
    let root = ui.add_expanding(ui.root(), Column::new().spacing(SPACING))?;
    let bar = TabBar::new()
        .hides_single()
        .on_select(|tab| Message::Tab(TabDid::Select(tab)))
        .on_close(|tab| Message::Tab(TabDid::Close(tab)))
        .on_move(|_, _| Message::Tab(TabDid::Move))
        .on_pull(pull)
        .on_drop(accept(), |got, before| Message::TabCame(got, Some(before)));
    let bar = ui.add(root, bar)?;
    let tools = ui.add(root, Row::new().spacing(SPACING))?;
    let main_menu =
        ui.add(tools, Button::new("", Message::Do(Command::MainMenu)).icon(Icon::Menu))?;
    ui.set_tip(main_menu, "Menu")?;
    let path = ui.add_view(tools, path_bar(), PATH_MIN)?;
    let location = ui.add_expanding(tools, Field::new().on_submit(Message::Typed))?;
    ui.set_visible(location, false)?;
    let edit = ui.add(tools, Button::new("", Message::Do(Command::Location)).icon(Icon::Edit))?;
    ui.set_tip(edit, "Type a location (Ctrl+L)")?;
    let pages = ui.add_expanding(root, Column::new())?;
    let status_row = ui.add(root, Row::new().spacing(SPACING))?;
    let status = ui.add_view(status_row, StatusLine::default(), STATUS_MIN)?;
    // A click there leaves the keyboard with the files.
    ui.keep_from_keyboard(status)?;
    // The buttons stay as they are, at the bottom, when the line shows more than one.
    let beside = ui.add(status_row, Column::new().spacing(0))?;
    ui.add_expanding(beside, Column::new())?;
    let line = ui.add(beside, Row::new().spacing(SPACING))?;
    let sort = ui.add(line, Button::new("", Message::Do(Command::NextSort)).compact())?;
    let hidden = Toggle::button(".*").compact().on_change(|_| Message::Do(Command::ToggleHidden));
    let hidden = ui.add(line, hidden)?;
    ui.set_tip(hidden, "Show hidden files (Ctrl+H)")?;
    ui.on_menu(line, Message::Do(Command::FolderMenu))?;
    ui.accept_drops_anywhere(accept(), |got| Message::TabCame(got, None));
    ui.on_key(|key: Key, held: Modifiers| {
        let command = shortcut(key, held).map(Message::Shortcut);
        command.or_else(|| (key == Key::Escape).then_some(Message::Escape))
    });
    ui.on_button(|button| match button {
        MouseButton::Back => Some(Message::Do(Command::Back)),
        MouseButton::Forward => Some(Message::Do(Command::Forward)),
        MouseButton::Left | MouseButton::Middle | MouseButton::Right => None,
    });
    let parts = Parts { bar, main_menu, path, location, pages, status, status_row, sort, hidden };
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

impl Tab {
    /// Notes that it shows `place` from now on.
    pub(crate) fn moves_to(&mut self, place: &Place) {
        if !self.deep.is_under(place) {
            self.deep = place.clone();
        }
        self.place = place.clone();
        self.message = None;
        self.wanted = None;
    }

    pub(crate) fn focus(&self, ui: &mut Ui<Message>) -> Result<(), UiError> {
        match &self.document {
            Some(document) => document.focus(ui),
            None => ui.focus(self.files),
        }
    }

    /// What it takes along to another window.
    pub(crate) fn moved(&self, mark: u64) -> MovedTab {
        let History { back, forward } = self.history.clone();
        let (place, deep) = (self.place.clone(), self.deep.clone());
        MovedTab { mark, place, deep, back, forward, document: None }
    }

    /// Goes on where one from another window was.
    pub(crate) fn take_on(&mut self, moved: MovedTab) {
        self.deep = moved.deep;
        self.history = History { back: moved.back, forward: moved.forward };
    }

    /// What is selected, as it is now: safe to keep while the folder changes.
    pub(crate) fn selected(
        &self,
        ui: &Ui<Message>,
        config: &Config,
        types: &TypeTable,
    ) -> Result<Arc<[Item]>, UiError> {
        let view = ui.view(self.files)?.view();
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

impl FileWindow {
    /// Fills a new window. It has no tab yet.
    pub(crate) fn new(ui: &mut Ui<Message>, showing: Showing) -> Result<Self, UiError> {
        Ok(Self {
            parts: build(ui, showing)?,
            showing,
            tabs: Vec::new(),
            active: None,
            closed: Vec::new(),
            visits: 0,
            is_typing: false,
            said: String::new(),
        })
    }

    /// The tab that is shown. None only before there is any.
    pub(crate) fn active(&self) -> Option<&Tab> {
        self.tabs.iter().find(|tab| Some(tab.id) == self.active)
    }

    pub(crate) fn active_mut(&mut self) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|tab| Some(tab.id) == self.active)
    }

    pub(crate) fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|tab| tab.id == id)
    }

    /// Where the active tab is among the others.
    pub(crate) fn active_at(&self) -> usize {
        self.tabs.iter().position(|tab| Some(tab.id) == self.active).unwrap_or(0)
    }

    /// The number of the next visit to a folder.
    pub(crate) fn next_visit(&mut self) -> u64 {
        self.visits = self.visits.saturating_add(1);
        self.visits
    }

    /// Adds a tab at place `at` among the others. What it shows is still to come.
    pub(crate) fn add_tab(
        &mut self,
        ui: &mut Ui<Message>,
        at: usize,
        place: &Place,
        icons: &Arc<Icons>,
        clock: &Clock,
    ) -> Result<TabId, UiError> {
        let bar = self.parts.bar;
        let page = ui.add_expanding(self.parts.pages, Column::new())?;
        let trouble = Trouble::build(ui, page)?;
        let folder = Folder::new(self.showing.sort_by, self.showing.shows_hidden);
        let files = Files::new(place.clone(), folder, Arc::clone(icons), clock.clone());
        let files = ui.add_view(page, files, FILES_MIN)?;
        let id = ui.insert_tab(bar, at, "")?;
        ui.set_tab_page(bar, id, page)?;
        let tab = Tab {
            id,
            page,
            trouble,
            files,
            place: place.clone(),
            deep: place.clone(),
            history: History::default(),
            live: None,
            visit: 0,
            message: None,
            awaited: Vec::new(),
            wanted: None,
            document: None,
        };
        self.tabs.insert(at.min(self.tabs.len()), tab);
        self.active = self.active.or(Some(id));
        if let Some(active) = self.active {
            ui.select_tab(bar, active)?;
        }
        Ok(id)
    }

    /// Takes a tab away, to be had back. False if it was the last one, which stays.
    pub(crate) fn remove_tab(&mut self, ui: &mut Ui<Message>, id: TabId) -> Result<bool, UiError> {
        if self.tabs.len() <= 1 {
            return Ok(false);
        }
        let Some((at, tab)) = self.take_tab(ui, id)? else { return Ok(true) };
        if self.closed.len() >= CLOSED_MAX {
            self.closed.remove(0);
        }
        let document = tab.document.map(|document| (document.item, document.application));
        self.closed.push(Closed { place: tab.place, history: tab.history, document, at });
        Ok(true)
    }

    /// Takes a tab away, and gives it with the place that it had.
    pub(crate) fn take_tab(
        &mut self,
        ui: &mut Ui<Message>,
        id: TabId,
    ) -> Result<Option<(usize, Tab)>, UiError> {
        let Some(at) = self.tabs.iter().position(|tab| tab.id == id) else { return Ok(None) };
        let tab = self.tabs.remove(at);
        ui.remove_tab(self.parts.bar, id)?;
        ui.remove(tab.page)?;
        self.active = ui.selected_tab(self.parts.bar)?;
        Ok(Some((at, tab)))
    }

    /// Shows a tab. The keyboard goes to what is in it.
    pub(crate) fn select_tab(&mut self, ui: &mut Ui<Message>, id: TabId) -> Result<(), UiError> {
        ui.select_tab(self.parts.bar, id)?;
        self.active = Some(id);
        self.stop_typing(ui)
    }

    /// Takes over the order that the user gave the tabs.
    pub(crate) fn follow_order(&mut self, ui: &Ui<Message>) -> Result<(), UiError> {
        let order = ui.tabs(self.parts.bar)?;
        self.tabs.sort_by_key(|tab| order.iter().position(|&id| id == tab.id));
        Ok(())
    }

    /// Lets a place be typed instead of showing the path.
    pub(crate) fn start_typing(&mut self, ui: &mut Ui<Message>) -> Result<(), UiError> {
        let Some(place) = self.active().map(|tab| tab.place.to_string()) else { return Ok(()) };
        self.is_typing = true;
        ui.set_visible(self.parts.path, false)?;
        ui.set_visible(self.parts.location, true)?;
        ui.set_text(self.parts.location, &place)?;
        ui.focus(self.parts.location)?;
        ui.select(self.parts.location, 0..place.len())
    }

    /// Shows the path again. The keyboard goes to what the tab shows.
    pub(crate) fn stop_typing(&mut self, ui: &mut Ui<Message>) -> Result<(), UiError> {
        self.is_typing = false;
        // The files first: what hides with the keyboard would give it to a neighbour.
        if let Some(tab) = self.active() {
            tab.focus(ui)?;
        }
        ui.set_visible(self.parts.location, false)?;
        ui.set_visible(self.parts.path, true)
    }

    /// Has the titles and the path say where the tabs are. `home` is that of the machine that the
    /// active one is on.
    pub(crate) fn show_places(
        &self,
        ui: &mut Ui<Message>,
        home: Option<&Place>,
    ) -> Result<(), UiError> {
        for tab in &self.tabs {
            let (title, place) = match &tab.document {
                Some(document) => (document.tab_title(), &document.item.place),
                None => (tab.place.shown_name(), &tab.place),
            };
            ui.set_tab_title(self.parts.bar, tab.id, title)?;
            ui.set_tab_tip(self.parts.bar, tab.id, place.to_string())?;
        }
        let Some(tab) = self.active() else { return Ok(()) };
        let title = tab.document.as_ref().map(|document| document.title.clone());
        ui.set_title(title.unwrap_or_else(|| self.showing.title(&tab.place)));
        let home = home.filter(|home| tab.place.is_under(home));
        let crumbs = crumbs(&tab.deep, home);
        let current = crumbs.iter().position(|(_, place)| *place == tab.place).unwrap_or(0);
        ui.update_view(self.parts.path, |path| path.show(crumbs, current))
    }

    /// Has the status line say what goes on with files that are open.
    pub(crate) fn show_activity(
        &self,
        ui: &mut Ui<Message>,
        text: &str,
        is_passing: bool,
    ) -> Result<(), UiError> {
        ui.update_view(self.parts.status, |line| line.show_activity(text.to_owned(), is_passing))?;
        self.show_status_row(ui)
    }

    /// Most applications have such a line of their own, and two of them only take room: over a document
    /// it is there when it says something.
    fn show_status_row(&self, ui: &mut Ui<Message>) -> Result<(), UiError> {
        let has_document = self.active().is_some_and(|tab| tab.document.is_some());
        let is_needed = !has_document || !ui.view(self.parts.status)?.is_empty();
        ui.set_visible(self.parts.status_row, is_needed)
    }

    /// Has the status line say what holds.
    pub(crate) fn show_status(&mut self, ui: &mut Ui<Message>) -> Result<(), UiError> {
        let Some(tab) = self.active() else { return Ok(()) };
        if let Some(document) = &tab.document {
            let text = tab.message.clone().unwrap_or_else(|| document.said());
            self.said.clone_from(&text);
            ui.update_view(self.parts.status, |line| line.show_folder(text))?;
            ui.update_view(self.parts.status, |line| line.show_git(String::new(), String::new()))?;
            return self.show_status_row(ui);
        }
        self.show_status_row(ui)?;
        let view = ui.view(tab.files)?.view();
        let text = tab.message.clone().unwrap_or_else(|| status(view, &tab.place));
        let state = view.folder().state().clone();
        let git = view.git();
        let summary = git.error.clone().or_else(|| git.summary.clone());
        let tip = match (&git.error, &git.upstream) {
            (Some(_), _) => "Git couldn't show this folder's status".to_owned(),
            (None, Some(upstream)) => {
                format!("Git: the branch and its changes, compared with {upstream}")
            }
            (None, None) => "Git: the branch and its changes".to_owned(),
        };
        self.said.clone_from(&text);
        ui.update_view(self.parts.status, |line| line.show_folder(text))?;
        if let Some(tab) = self.active() {
            tab.trouble.show(ui, &tab.place, &state)?;
        }
        ui.update_view(self.parts.status, |line| line.show_git(summary.unwrap_or_default(), tip))
    }
}
