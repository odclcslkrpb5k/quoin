//! The program: its windows, and what each message does.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::sync::Arc;

use base::Error;
use client::{FolderNews, LiveFolder, Machines, Starter};
use desktop::{App as Application, Applications, Folders, load_views, save_view};
use logic::{
    Clip, Config, Item, Opening, Place, TypeTable, ViewKind, Views, format_gnome, format_places,
    format_text, format_uri_list,
};
use paranoid_ui::{
    App, Id, Launch, LaunchToken, Menu, Offer, Program, Rect, Ui, UiError, WindowId,
};
use view::{Folder, Update};

use crate::files::{Clock, Files};
use crate::icons::Icons;
use crate::menu::Making;
use crate::message::{Act, Chosen, Happened, Message, News};
use crate::shortcuts::Command;
use crate::window::{FileWindow, Showing, build, mode, new_window, next_sort, title};

/// Files as file managers copy them, with whether they are cut.
const GNOME: &str = "x-special/gnome-copied-files";
/// Files as everybody else does.
const URIS: &str = "text/uri-list";
/// From Quoin to Quoin: files of other machines too.
const PLACES: &str = "x-special/quoin-locations";

/// What the program is made of.
#[derive(Debug)]
pub struct Setup {
    pub folders: Folders,
    pub config: Config,
    pub types: Arc<TypeTable>,
    pub icons: Arc<Icons>,
    pub machines: Arc<Machines>,
    pub clock: Clock,
}

#[derive(Debug)]
pub struct Quoin {
    setup: Setup,
    views: Views,
    windows: BTreeMap<WindowId, FileWindow>,
}

/// What a window shows, for whoever has no eyes: the tests.
#[derive(Clone, Debug)]
pub struct Seen {
    pub place: Place,
    /// The status line's text.
    pub status: String,
    pub files: Id<Files>,
}

/// Which way a window goes to its next folder.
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
        Self { setup, views, windows: BTreeMap::new() }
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
        let (place, status) = (window.place.clone(), window.said.clone());
        Some(Seen { place, status, files: window.parts.files })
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
        let Setup { config, icons, clock, .. } = &self.setup;
        // A name that is asked for is shown, hidden or not.
        let has_hidden = names.iter().any(|name| name.as_encoded_bytes().starts_with(b"."));
        let shows_hidden = config.shows_hidden || has_hidden;
        let showing = Showing { sort_by: config.sort_by, shows_hidden };
        let window = new_window(place, config);
        let Some((id, parts)) = program.open(window, |ui| build(ui, showing, icons, clock))? else {
            return Ok(());
        };
        let window = FileWindow {
            parts,
            place: place.clone(),
            history: crate::history::History::default(),
            showing,
            live: None,
            visit: 0,
            message: None,
            awaited: Vec::new(),
            said: String::new(),
        };
        self.windows.insert(id, window);
        self.visit(program, id, place, names)
    }

    /// How a folder is shown: as was chosen for it, else as the settings say, else in Compact.
    fn kind(&self, place: &Place) -> ViewKind {
        self.views.get(place).unwrap_or_else(|| {
            let has_icons = self.setup.config.icon_folders.contains(place);
            if has_icons { ViewKind::Icons } else { ViewKind::Compact }
        })
    }

    /// Shows a folder, and hears of its changes from here on.
    fn visit(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        place: &Place,
        names: Vec<OsString>,
    ) -> Result<(), UiError> {
        let mode = mode(self.kind(place), &self.setup.config);
        let Some(window) = self.windows.get_mut(&id) else { return Ok(()) };
        // First: two watches of the same folder would be one too many.
        window.live = None;
        window.visit = window.visit.saturating_add(1);
        window.place = place.clone();
        window.message = None;
        window.awaited.clone_from(&names);
        let visit = window.visit;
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
            Ok(live) => window.live = Some(live),
            Err(error) => window.message = Some(error.text),
        }
        let folder = Folder::new(window.showing.sort_by, window.showing.shows_hidden);
        let title = title(place, &self.setup.config);
        let Some(ui) = program.window(id) else { return Ok(()) };
        ui.set_title(title);
        ui.update_view(window.parts.files, |files| {
            files.change(|view, now| {
                view.open(folder);
                view.set_mode(mode);
                view.select_names(names, now);
            })
        })?;
        window.show_status(ui)
    }

    /// Goes to a folder, unless it is the one that is shown.
    fn go(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        place: &Place,
        going: &Going,
    ) -> Result<(), UiError> {
        let Some(window) = self.windows.get_mut(&id) else { return Ok(()) };
        if window.place == *place {
            return Ok(());
        }
        // Coming up out of a folder, that one is where one is.
        let was = &window.place;
        let names = was.is_child_of(place).then(|| was.name().to_owned());
        if matches!(going, Going::On) {
            window.history.leave(was.clone());
        }
        self.visit(program, id, place, names.into_iter().collect())
    }

    fn say(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        text: impl Into<String>,
    ) -> Result<(), UiError> {
        match (self.windows.get_mut(&id), program.window(id)) {
            (Some(window), Some(ui)) => {
                window.message = Some(text.into());
                window.show_status(ui)
            }
            _ => Ok(()),
        }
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
        let Some(window) = self.windows.get_mut(&id).filter(|window| window.visit == visit) else {
            return Ok(());
        };
        let Some(ui) = program.window(id) else { return Ok(()) };
        ui.update_view(window.parts.files, |files| files.hear(news).1)?;
        let state = ui.view(window.parts.files)?.view().folder().state();
        let Some(instead) = window.instead(state) else { return window.show_status(ui) };
        let name = window.place.name().to_owned();
        self.visit(program, id, &instead, vec![name])
    }

    // ---- how folders are shown

    fn show_as(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        kind: ViewKind,
    ) -> Result<(), UiError> {
        let Some(window) = self.windows.get(&id) else { return Ok(()) };
        let place = window.place.clone();
        if self.kind(&place) == kind {
            return Ok(());
        }
        let saved = save_view(&self.setup.folders, &mut self.views, &place, Some(kind));
        let mode = mode(kind, &self.setup.config);
        if let Some(ui) = program.window(id) {
            ui.update_view(window.parts.files, |files| {
                files.change(|view, _| view.set_mode(mode))
            })?;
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
        ui.update_view(window.parts.files, |files| {
            files.change(|view, _| {
                view.set_sort_by(showing.sort_by);
                view.set_shows_hidden(showing.shows_hidden);
            })
        })?;
        window.parts.show_showing(ui, showing)?;
        window.show_status(ui)
    }

    // ---- opening

    fn selected(
        &self,
        program: &mut Program<Message>,
        id: WindowId,
    ) -> Result<Arc<[Item]>, UiError> {
        match (self.windows.get(&id), program.window(id)) {
            (Some(window), Some(ui)) => window.selected(ui, &self.setup.config, &self.setup.types),
            _ => Ok(Arc::new([])),
        }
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
    fn applications(&self) -> Applications {
        Applications::load(&self.setup.folders)
    }

    /// Asks for the token that brings an application's window to the front, and then starts it.
    fn launch(
        program: &mut Program<Message>,
        id: WindowId,
        app: Arc<Application>,
        items: Arc<[Item]>,
    ) {
        let mut launch = Launch::new(&app.name).desktop_file(&app.id);
        if let Some(icon) = &app.icon {
            launch = launch.icon(icon);
        }
        if app.is_announced {
            launch = launch.announced();
        }
        program.launch(launch, move |token| Message::Start { window: Some(id), token, app, items });
    }

    fn start(
        &mut self,
        program: &mut Program<Message>,
        id: Option<WindowId>,
        token: &LaunchToken,
        app: &Application,
        items: &[Item],
    ) -> Result<(), UiError> {
        let word = OsStr::new(token.as_str());
        let environment = [("DESKTOP_STARTUP_ID", word), ("XDG_ACTIVATION_TOKEN", word)];
        let apps = self.applications();
        let started = self.with_starter(&apps, &environment, |with| with.open_with(app, items));
        if started.is_err() {
            token.failed();
        }
        match id {
            Some(id) => self.report(program, id, "Couldn't open", started),
            None => Ok(()),
        }
    }

    /// Opens items: one folder here, several in windows of their own; programs run, and files go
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
        let mut for_apps = Vec::new();
        for item in items {
            let opening = item.opening();
            match opening {
                Opening::Enter => self.open(program, &item.place, Vec::new())?,
                Opening::Run | Opening::RunInTerminal => {
                    let is_in_terminal = opening == Opening::RunInTerminal;
                    let run = |with: &Starter<'_>| with.run(item, is_in_terminal, here);
                    let run = self.with_starter(&apps, &[], run);
                    self.report(program, id, &item.shown, run)?;
                }
                Opening::WithApplication => for_apps.push(item.clone()),
            }
        }
        match self.with_starter(&apps, &[], |with| with.by_app(&for_apps)) {
            Ok(groups) => {
                for (app, items) in groups {
                    Self::launch(program, id, app, items.into());
                }
                Ok(())
            }
            Err(error) => self.report(program, id, "Open", Err(error)),
        }
    }

    // ---- menus

    fn show_menu(
        &self,
        program: &mut Program<Message>,
        id: WindowId,
        by: Option<Rect>,
    ) -> Result<(), UiError> {
        let mut items = self.selected(program, id)?;
        let Some(window) = self.windows.get(&id) else { return Ok(()) };
        let is_background = items.is_empty();
        if is_background {
            items = Arc::new([Item::folder(window.place.clone(), &self.setup.types)]);
        }
        let apps = self.applications();
        let making = Making {
            config: &self.setup.config,
            apps: &apps,
            here: &window.place,
            sort_by: window.showing.sort_by,
            shows_hidden: window.showing.shows_hidden,
        };
        let menu: Menu<Message> = making.menu(&items, is_background);
        let Some(ui) = program.window(id) else { return Ok(()) };
        match by {
            Some(_) => ui.open_menu_by(window.parts.files, by, menu)?,
            None => ui.open_menu(menu),
        }
        Ok(())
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
            Act::OpenInWindow => {
                return items
                    .iter()
                    .try_for_each(|item| self.open(program, &item.place, Vec::new()));
            }
            Act::OpenWith(app) => {
                Self::launch(program, id, Arc::clone(app), Arc::clone(items));
                return Ok(());
            }
            Act::Cut | Act::Copy => return self.copy(program, id, items, *act == Act::Cut),
            Act::CopyPath => return self.copy_paths(program, id, items),
            Act::SortBy(by) => {
                return self.set_showing(program, id, |showing| showing.sort_by = *by);
            }
            Act::ToggleHidden => {
                return self.command(program, id, Command::ToggleHidden);
            }
            Act::Later => return Ok(()),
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

    // ---- the clipboard

    fn copy(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        items: &[Item],
        is_cut: bool,
    ) -> Result<(), UiError> {
        let Some(ui) = program.window(id).filter(|_| !items.is_empty()) else { return Ok(()) };
        ui.copy(offer(items, is_cut));
        let (count, what) = (items.len(), if items.len() == 1 { "item" } else { "items" });
        let done = if is_cut { "cut" } else { "copied" };
        self.say(program, id, format!("{count} {what} {done}"))
    }

    fn copy_paths(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        items: &[Item],
    ) -> Result<(), UiError> {
        let Some(ui) = program.window(id) else { return Ok(()) };
        ui.copy(Offer::new().text(paths_text(items)));
        let many = items.len();
        let said = if many == 1 { "Path copied".into() } else { format!("{many} paths copied") };
        self.say(program, id, said)
    }

    // ---- everything

    fn command(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        command: Command,
    ) -> Result<(), UiError> {
        let Some(window) = self.windows.get_mut(&id) else { return Ok(()) };
        let here = window.place.clone();
        match command {
            Command::Back => match window.history.go_back(&here) {
                Some(place) => self.go(program, id, &place, &Going::Within),
                None => Ok(()),
            },
            Command::Forward => match window.history.go_forward(&here) {
                Some(place) => self.go(program, id, &place, &Going::Within),
                None => Ok(()),
            },
            Command::Up => self.go(program, id, &here.parent(), &Going::On),
            Command::Home => match Place::here(&self.setup.folders.home) {
                Some(home) => self.go(program, id, &home, &Going::On),
                None => Ok(()),
            },
            Command::ToggleHidden => {
                self.set_showing(program, id, |showing| showing.shows_hidden ^= true)
            }
            Command::NextSort => self.set_showing(program, id, |showing| {
                showing.sort_by = next_sort(showing.sort_by);
            }),
            Command::Terminal => {
                let apps = self.applications();
                let started = self.with_starter(&apps, &[], |with| with.terminal(&here));
                self.report(program, id, "Terminal", started)
            }
            Command::NewWindow => self.open(program, &here, Vec::new()),
            Command::CloseWindow => {
                program.close(id);
                Ok(())
            }
            Command::Copy | Command::Cut => {
                let items = self.selected(program, id)?;
                self.copy(program, id, &items, command == Command::Cut)
            }
            Command::Show(kind) => self.show_as(program, id, kind),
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
                    window.message = None;
                    window.show_status(ui)
                }
                _ => Ok(()),
            },
            Happened::Open => {
                let items = self.selected(program, id)?;
                let Some(window) = self.windows.get(&id) else { return Ok(()) };
                let here = window.place.clone();
                self.open_items(program, id, &items, &here)
            }
            Happened::Menu(by) => self.show_menu(program, id, by),
            Happened::Focused => {
                let window = self.windows.get(&id);
                if let Some(live) = window.and_then(|window| window.live.as_ref()) {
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
            if let Some(ui) = program.window(id) {
                let ui: &mut Ui<Message> = ui;
                ui.update_view(window.parts.files, |files| files.change(|_, _| {}))?;
            }
        }
        Ok(())
    }
}

/// The text for items: their paths, as `host:/path` where they are on another machine.
fn paths_text(items: &[Item]) -> String {
    let paths: Option<Vec<_>> =
        items.iter().map(|item| item.place.as_local().map(ToOwned::to_owned)).collect();
    if let Some(paths) = paths {
        return format_text(&paths);
    }
    let shown: Vec<String> = items.iter().map(|item| item.place.to_string()).collect();
    shown.join("\n")
}

/// Files for the clipboard, in every format that they can be had in.
fn offer(items: &[Item], is_cut: bool) -> Offer {
    let places = Clip { is_cut, items: items.iter().map(|item| item.place.clone()).collect() };
    let paths: Option<Vec<_>> =
        items.iter().map(|item| item.place.as_local().map(ToOwned::to_owned)).collect();
    let text = paths_text(items);
    let mut offer = Offer::new().format(PLACES, move || format_places(&places).into_bytes());
    if let Some(paths) = paths {
        let uris = format_uri_list(&paths);
        let gnome = Clip { is_cut, items: paths };
        offer = offer
            .format(GNOME, move || format_gnome(&gnome).into_bytes())
            .format(URIS, move || uris.clone().into_bytes());
    }
    offer.text(text)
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
        match (message, from) {
            (Message::News { window, visit, news }, _) => self.hear(program, window, visit, news),
            (Message::IconsReady, _) => self.redraw_all(program),
            (Message::DesktopChanged, _) => {
                self.follow_desktop(program);
                self.redraw_all(program)
            }
            (Message::Start { window, token, app, items }, _) => {
                self.start(program, window, &token, &app, &items)
            }
            (Message::Files(what), Some(id)) => self.happened(program, id, what),
            (Message::Do(command), Some(id)) => self.command(program, id, command),
            (Message::Chosen(chosen), Some(id)) => self.chosen(program, id, &chosen),
            // These come from windows alone.
            (Message::Files(_) | Message::Do(_) | Message::Chosen(_), None) => Ok(()),
        }
    }
}
