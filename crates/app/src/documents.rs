//! Files that are shown in a tab, each by a whole application of its own: paranoid-ui's docs/embedding.md.
//!
//! The document belongs to the application, which saves it and asks about it. It lies over the folder of
//! its tab: that stays as it was, and is what "back" shows again. Nothing that the user does there is
//! done to the files of the folder beneath.

use std::ffi::OsString;
use std::fmt;
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use base::{Entry, EntryKind, to_shown};
use desktop::{Applications, DeviceId};
use logic::{Item, Place};
use paranoid_ui::{
    AllInstalled, Column, Embed, EmbedFile, EmbedNews, EmbedsClosed, Id, Installed as EmbedApp,
    Key, Modifiers, Program, Size, TabId, Ui, UiError, WindowId,
};

use crate::drives::DriveAct;
use crate::message::{Message, TabDid};
use crate::quoin::{Quoin, Setup};
use crate::shortcuts::{Command, shortcut};
use crate::window::Tab;

/// The least room for a document, as for files.
const DOCUMENT_MIN: Size = Size::new(200, 100);

/// Finds the applications that can show files in a tab. Each time anew, as the other applications are:
/// the user may have installed one a moment ago.
#[derive(Clone)]
pub struct Installed(Rc<dyn Fn() -> AllInstalled>);

impl Installed {
    pub fn new(read: impl Fn() -> AllInstalled + 'static) -> Self {
        Self(Rc::new(read))
    }

    pub(crate) fn read(&self) -> AllInstalled {
        (self.0)()
    }
}

impl fmt::Debug for Installed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Installed").finish_non_exhaustive()
    }
}

/// The application that shows this in a tab, if there is one: for the nearest of the kinds that the file
/// is of, and of several the one that opens such files as a rule.
pub(crate) fn shown_by(
    installed: &AllInstalled,
    apps: &Applications,
    item: &Item,
) -> Option<EmbedApp> {
    // What is on another machine would be a copy here that nobody takes back.
    if !item.is_file() || item.place.as_local().is_none() {
        return None;
    }
    let usual = apps.default_for(&item.type_name);
    let is_usual =
        |id: &str| usual.as_ref().is_some_and(|app| app.id.strip_suffix(".desktop") == Some(id));
    let found = apps.kinds(&item.type_name).into_iter().find_map(|kind| {
        let of_it = || installed.for_media(&kind);
        of_it().find(|found| is_usual(&found.id)).or_else(|| of_it().next())
    });
    found.cloned()
}

/// What comes after a document, once its application lets it go.
#[derive(Clone, Debug)]
pub enum After {
    /// Its tab closes.
    Close,
    /// The tab shows this folder, with these names selected.
    Go(Place, Vec<OsString>),
}

/// What the user wanted, for which documents have to be closed first.
#[derive(Clone, Debug)]
pub enum Then {
    /// Something else in the tab of the one document.
    Leave(After),
    CloseWindow,
    /// A device is to be let go, and the documents are on it.
    Drive(DeviceId, DriveAct),
}

/// A document, by its window and its tab.
pub type At = (WindowId, TabId);

/// A file that an application shows in a tab.
#[derive(Debug)]
pub(crate) struct Document {
    /// The file that it shows by now: another one after "Save As".
    pub(crate) item: Item,
    pub(crate) application: EmbedApp,
    /// Everything that is in the tab because of it.
    page: Id<Column>,
    embed: Id<Embed<Message>>,
    /// Something in it would be lost.
    is_unsaved: bool,
    /// For the window, in the application's words, as the next two are.
    pub(crate) title: String,
    status: String,
    /// How much is done, of how much.
    progress: (u64, u64),
    /// It doesn't answer.
    hangs: bool,
    /// It is on its way here from another window, and may yet stay there.
    is_coming: bool,
}

impl Document {
    fn build(
        ui: &mut Ui<Message>,
        window: WindowId,
        tab: TabId,
        page: Id<Column>,
        item: Item,
        application: EmbedApp,
    ) -> Result<Self, UiError> {
        let page = ui.add_expanding(page, Column::new())?;
        let tell = move |news| Message::Embedded { window, tab, news };
        let embed = ui.add_embed(page, DOCUMENT_MIN, tell)?;
        let title = item.shown.clone();
        Ok(Self {
            item,
            application,
            page,
            embed,
            is_unsaved: false,
            title,
            status: String::new(),
            progress: (0, 0),
            hangs: false,
            is_coming: false,
        })
    }

    /// Starts the application. `file` may say where in it to begin.
    fn start(&self, ui: &mut Ui<Message>, file: Option<EmbedFile>) -> Result<(), UiError> {
        let Some(file) = file.or_else(|| file_of(&self.item)) else { return Ok(()) };
        ui.show_in(self.embed, &self.application.application, file)?;
        self.focus(ui)
    }

    /// What the last program said holds no longer.
    fn forget(&mut self) {
        self.title.clone_from(&self.item.shown);
        self.status.clear();
        self.progress = (0, 0);
        (self.is_unsaved, self.hangs) = (false, false);
    }

    pub(crate) const fn embed(&self) -> Id<Embed<Message>> {
        self.embed
    }

    pub(crate) fn focus(&self, ui: &mut Ui<Message>) -> Result<(), UiError> {
        ui.focus(self.embed)
    }

    /// For its tab. Applications title their windows each in their own way, mostly too long for a tab.
    pub(crate) fn tab_title(&self) -> String {
        let mark = if self.is_unsaved { "*" } else { "" };
        format!("{mark}{}", self.item.shown)
    }

    /// For the status line.
    pub(crate) fn said(&self) -> String {
        let (done, of) = self.progress;
        if done == 0 && of == 0 {
            return self.status.clone();
        }
        // Of an unknown whole there is no part to name.
        let percent = u128::from(done).saturating_mul(100).checked_div(u128::from(of));
        percent.map_or_else(|| "Working…".to_owned(), |percent| format!("{}%", percent.min(100)))
    }
}

/// How the toolkit hears of a file, if it is on this machine.
pub(crate) fn file_of(item: &Item) -> Option<EmbedFile> {
    EmbedFile::new(item.place.as_local()?, item.type_name.as_str())
}

/// Whether a key that the application had no use for is one for the window: where to go, and nothing that
/// is done to a file. The user was in the document, and not among the files.
fn comes_back(command: Command) -> bool {
    use Command as C;
    matches!(command, C::Back | C::Forward | C::Up | C::Home | C::HomeHere | C::Properties)
}

/// A file that an application names, by its name alone: this may not wait for a disk. If it is no file after
/// all, whoever opens it says so, and nothing is ever run.
pub(crate) fn item_at(setup: &Setup, path: &Path) -> Option<Item> {
    let place = Place::here(path).filter(|place| !place.is_root())?;
    let entry = Entry {
        name: place.name().to_owned(),
        kind: EntryKind::File,
        is_link: false,
        is_unreadable: false,
        is_executable: false,
        size: 0,
        mtime_ns: 0,
    };
    Item::new(&setup.config, &setup.types, &place.parent(), &entry).ok()
}

impl Quoin {
    /// Opens items in tabs of their own, and shows the first.
    pub(crate) fn open_in_tabs(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        items: &[Item],
    ) -> Result<(), UiError> {
        let (mut first, mut left_out) = (None, None);
        let (installed, apps) = (self.setup.installed.read(), self.applications());
        let mut at = self.windows.get(&id).map_or(0, |window| window.active_at().saturating_add(1));
        for item in items {
            let tab = if item.is_folder() {
                self.open_tab(program, id, &item.place, Vec::new(), false, Some(at))?
            } else if let Some(application) = shown_by(&installed, &apps, item) {
                self.open_document(program, id, item, application, at, None)?
            } else {
                left_out = left_out.or(Some(item));
                continue;
            };
            at = at.saturating_add(1);
            first = first.or(tab);
        }
        if let Some(tab) = first {
            self.tab_did(program, id, TabDid::Select(tab))?;
        }
        match left_out {
            Some(item) => {
                let mut text = format!("No application can show “{}” in a tab", item.shown);
                // One that is there and doesn't count is mostly why, with what to do about it.
                if let Some((path, why)) = installed.refused.first() {
                    text = format!("{text}. {}: {why}", to_shown(path.as_os_str().as_bytes()));
                }
                self.say(program, id, text)
            }
            None => Ok(()),
        }
    }

    /// Opens a file in a tab of its own, on the folder that it is in. The tab is still to be selected.
    pub(crate) fn open_document(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        item: &Item,
        application: EmbedApp,
        at: usize,
        file: Option<EmbedFile>,
    ) -> Result<Option<TabId>, UiError> {
        let names = vec![item.place.name().to_owned()];
        let tab = self.open_tab(program, id, &item.place.parent(), names, false, Some(at))?;
        let Some((tab, ui)) = self.tab_and_ui(program, id, tab) else { return Ok(None) };
        let document = Document::build(ui, id, tab.id, tab.page, item.clone(), application)?;
        ui.set_visible(tab.files, false)?;
        document.start(ui, file)?;
        tab.document = Some(document);
        Ok(Some(tab.id))
    }

    /// Makes a tab ready for a document that comes from another window, and gives the view for it.
    pub(crate) fn expect_document(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        tab: TabId,
        item: Item,
        application: EmbedApp,
    ) -> Result<Option<Id<Embed<Message>>>, UiError> {
        let Some((shown, ui)) = self.tab_and_ui(program, id, Some(tab)) else { return Ok(None) };
        let mut document = Document::build(ui, id, tab, shown.page, item, application)?;
        document.is_coming = true;
        ui.set_visible(shown.files, false)?;
        document.focus(ui)?;
        let embed = document.embed;
        shown.document = Some(document);
        Ok(Some(embed))
    }

    /// A document didn't come here from another window, and goes on there. It isn't opened here instead: it
    /// would be open twice, and here without what is unsaved.
    fn document_stays(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        tab: TabId,
        item: &Item,
        why: &str,
    ) -> Result<(), UiError> {
        let text = format!("“{}” stays where it was: {why}", item.shown);
        if self.windows.get(&id).is_some_and(|window| window.tabs.len() > 1) {
            return self.document_refused(program, id, tab, Some(text));
        }
        // The window was made for it. The one that it is still in can say why.
        program.close(id);
        let is_it = |document: &Document| !document.is_coming && document.item.place == item.place;
        let mut windows = self.windows.iter().filter(|&(&other, _)| other != id);
        let from = windows.find(|(_, window)| {
            window.tabs.iter().filter_map(|tab| tab.document.as_ref()).any(is_it)
        });
        from.map(|(&from, _)| from).map_or(Ok(()), |from| self.say(program, from, text))
    }

    fn tab_and_ui<'a>(
        &'a mut self,
        program: &'a mut Program<Message>,
        id: WindowId,
        tab: Option<TabId>,
    ) -> Option<(&'a mut Tab, &'a mut Ui<Message>)> {
        Some((self.windows.get_mut(&id)?.tab_mut(tab?)?, program.window(id)?))
    }

    pub(crate) fn has_document(&self, id: WindowId, tab: TabId) -> bool {
        let tabs = self.windows.get(&id).into_iter().flat_map(|window| &window.tabs);
        tabs.filter(|other| other.id == tab).any(|tab| tab.document.is_some())
    }

    /// Leaves a document for something else, if its application agrees: it may have something unsaved.
    pub(crate) fn leave_document(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        tab: TabId,
        after: After,
    ) -> Result<(), UiError> {
        self.close_documents(program, id, &[(id, tab)], Then::Leave(after))
    }

    /// Closes a window, if the applications that show something in it agree.
    pub(crate) fn close_window(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
    ) -> Result<(), UiError> {
        let tabs = self.windows.get(&id).into_iter().flat_map(|window| &window.tabs);
        let with = tabs.filter(|tab| tab.document.is_some());
        let all: Vec<At> = with.map(|tab| (id, tab.id)).collect();
        self.close_documents(program, id, &all, Then::CloseWindow)
    }

    /// The documents under a folder, in all windows.
    pub(crate) fn documents_under(&self, folder: &Place) -> Vec<At> {
        let is_there =
            |tab: &&Tab| tab.document.as_ref().is_some_and(|of| of.item.place.is_under(folder));
        let all = self.windows.iter().flat_map(|(&id, window)| {
            window.tabs.iter().filter(is_there).map(move |tab| (id, tab.id))
        });
        all.collect()
    }

    /// Has applications close what they show: all of these, or none if the user wants to keep one. The
    /// toolkit asks them one after the other, and `documents_closed` goes on from there.
    pub(crate) fn close_documents(
        &mut self,
        program: &mut Program<Message>,
        window: WindowId,
        all: &[At],
        then: Then,
    ) -> Result<(), UiError> {
        let mut embeds = Vec::new();
        for &(id, tab) in all {
            let Some((shown, ui)) = self.tab_and_ui(program, id, Some(tab)) else { continue };
            let Some(document) = &shown.document else { continue };
            let view = ui.view(document.embed)?;
            if view.is_closing() {
                // The user has been asked already, and answers that first.
                return self.tab_did(program, id, TabDid::Select(tab));
            }
            // One that hangs answers nobody. It goes with its tab, if all others agree, and what is unsaved
            // there gets a window of its application's own.
            if view.is_open() && !document.hangs {
                embeds.push((id, document.embed, tab));
            }
        }
        let documents: Arc<[At]> = all.into();
        if embeds.is_empty() {
            return self.documents_closed(program, window, &documents, None, then);
        }
        let views: Vec<_> = embeds.iter().map(|&(id, embed, _)| (id, embed)).collect();
        program.close_embeds(&views, move |closed| {
            let stays = match closed {
                EmbedsClosed::All => None,
                EmbedsClosed::Stays(id, embed) => {
                    let is_it = |&&(other, view, _): &&(WindowId, Id<Embed<Message>>, TabId)| {
                        other == id && view == embed
                    };
                    embeds.iter().find(is_it).map(|&(id, _, tab)| (id, tab))
                }
            };
            Message::DocumentsClosed { window, documents, stays, then }
        });
        Ok(())
    }

    /// Does what the documents had to be closed for, unless one stays.
    pub(crate) fn documents_closed(
        &mut self,
        program: &mut Program<Message>,
        window: WindowId,
        documents: &[At],
        stays: Option<At>,
        then: Then,
    ) -> Result<(), UiError> {
        if let Some((id, tab)) = stays {
            // Its application has asked the user, who knows why.
            return self.tab_did(program, id, TabDid::Select(tab));
        }
        // While the user was asked, it may have gone to another window, and its tab with it.
        let is_gone = |&(id, tab): &At| !self.has_document(id, tab);
        match then {
            Then::Leave(_) if documents.iter().all(is_gone) => Ok(()),
            Then::Leave(after) => match (documents, after) {
                (&[(id, tab), ..], After::Close) => self.close_tab(program, id, tab),
                (&[(id, tab), ..], After::Go(place, names)) => {
                    self.show_folder(program, id, tab)?;
                    self.go_and_select_in(program, id, tab, &place, names)
                }
                ([], _) => Ok(()),
            },
            Then::CloseWindow => {
                program.close(window);
                Ok(())
            }
            Then::Drive(device, act) => {
                for &(id, tab) in documents {
                    self.show_folder(program, id, tab)?;
                }
                self.drive(program, window, device, act)
            }
        }
    }

    /// Takes the document away, and shows the folder beneath.
    fn show_folder(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        tab: TabId,
    ) -> Result<(), UiError> {
        let active = self.windows.get(&id).and_then(|window| window.active()).map(|tab| tab.id);
        let Some((shown, ui)) = self.tab_and_ui(program, id, Some(tab)) else { return Ok(()) };
        let Some(document) = shown.document.take() else { return Ok(()) };
        // What was said was about the document.
        shown.message = None;
        let files = shown.files;
        // The files first: what goes with the keyboard would give it to a neighbour.
        ui.set_visible(files, true)?;
        if active == Some(tab) {
            ui.focus(files)?;
        }
        ui.remove(document.page)?;
        self.show_window(program, id)
    }

    /// The application shows nothing here: its tab goes, or shows its folder if it is the only one.
    fn document_refused(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        tab: TabId,
        why: Option<String>,
    ) -> Result<(), UiError> {
        let (Some(window), Some(ui)) = (self.windows.get_mut(&id), program.window(id)) else {
            return Ok(());
        };
        if window.tabs.len() > 1 {
            window.take_tab(ui, tab)?;
            window.stop_typing(ui)?;
            self.show_window(program, id)?;
        } else {
            self.show_folder(program, id, tab)?;
        }
        why.map_or(Ok(()), |why| self.say(program, id, why))
    }

    /// An application said something of what it shows in a tab.
    pub(crate) fn embed_says(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        tab: TabId,
        news: EmbedNews,
    ) -> Result<(), UiError> {
        let named =
            if let EmbedNews::File(path) = &news { item_at(&self.setup, path) } else { None };
        let Some((shown, ui)) = self.tab_and_ui(program, id, Some(tab)) else { return Ok(()) };
        let Some(document) = &mut shown.document else { return Ok(()) };
        let (name, file) =
            (document.application.application.name().to_owned(), document.item.shown.clone());
        // With these it says what it has, as soon as it is here.
        if matches!(news, EmbedNews::Title(_) | EmbedNews::File(_) | EmbedNews::Unsaved(_)) {
            document.is_coming = false;
        }
        match news {
            EmbedNews::Ended(why) if document.is_coming => {
                let item = document.item.clone();
                return self.document_stays(program, id, tab, &item, &why);
            }
            // Only now: until then it might have stayed.
            EmbedNews::Moved => return self.tab_left(program, id, tab),
            EmbedNews::Title(title) => document.title = title,
            EmbedNews::Status(status) => document.status = status,
            EmbedNews::Progress { done, of } => document.progress = (done, of),
            EmbedNews::Hangs(hangs) => {
                document.hangs = hangs;
                // The user has asked for it to go already, and it goes without an answer.
                if hangs && ui.view(document.embed)?.is_closing() {
                    ui.update_view(document.embed, Embed::abandon)?;
                }
            }
            // A row above it says why, with a button to open it again.
            EmbedNews::Ended(_) | EmbedNews::OpenedAgain => document.forget(),
            EmbedNews::CloseMe => return self.leave_document(program, id, tab, After::Close),
            EmbedNews::Elsewhere => return self.document_refused(program, id, tab, None),
            EmbedNews::Refused(why) => {
                let why = format!("{name} can't show “{file}”: {why}");
                return self.document_refused(program, id, tab, Some(why));
            }
            EmbedNews::BringForward | EmbedNews::Asking => {
                self.tab_did(program, id, TabDid::Select(tab))?;
                program.raise(id);
                return Ok(());
            }
            EmbedNews::OpenOther { ask, file } => {
                return self.open_other(program, id, tab, ask, file);
            }
            EmbedNews::Unused(key, held) => return self.key_came_back(program, id, tab, key, held),
            EmbedNews::Unsaved(is_unsaved) => document.is_unsaved = is_unsaved,
            EmbedNews::File(_) => {
                // The same again would only lose what is known of the file.
                if let Some(item) = named.filter(|item| item.place != document.item.place) {
                    document.item = item;
                }
            }
        }
        self.show_window(program, id)
    }

    /// The user wants another file, from within a document: a link, or one that was open before.
    fn open_other(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        tab: TabId,
        ask: u32,
        file: EmbedFile,
    ) -> Result<(), UiError> {
        let (installed, apps) = (self.setup.installed.read(), self.applications());
        let found = item_at(&self.setup, file.path())
            .and_then(|item| Some((shown_by(&installed, &apps, &item)?, item)));
        let Some((shown, ui)) = self.tab_and_ui(program, id, Some(tab)) else { return Ok(()) };
        let Some(document) = &shown.document else { return Ok(()) };
        // With a no, the application opens it in a window of its own.
        ui.update_view(document.embed, |embed| embed.opened(ask, found.is_some()))?;
        let Some((application, item)) = found else { return Ok(()) };
        let at = self.windows.get(&id).map_or(0, |window| window.active_at().saturating_add(1));
        let file = file.media(item.type_name.as_str());
        match self.open_document(program, id, &item, application, at, Some(file))? {
            Some(tab) => self.tab_did(program, id, TabDid::Select(tab)),
            None => Ok(()),
        }
    }

    fn key_came_back(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        tab: TabId,
        key: Key,
        held: Modifiers,
    ) -> Result<(), UiError> {
        // It may come late, and the user be in another tab.
        let active = self.windows.get(&id).and_then(|window| window.active());
        let is_there = active.is_some_and(|active| active.id == tab);
        match shortcut(key, held).filter(|&command| is_there && comes_back(command)) {
            Some(command) => self.command(program, id, command),
            None => Ok(()),
        }
    }

    /// Does what a shortcut or a menu says while a document is shown. True if that was all.
    pub(crate) fn document_command(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        command: Command,
    ) -> Result<bool, UiError> {
        use Command as C;
        let tab = self.windows.get(&id).and_then(|window| window.active());
        let Some((tab, document)) = tab.and_then(|tab| Some((tab, tab.document.as_ref()?))) else {
            return Ok(false);
        };
        let (id_of_tab, here, item) = (tab.id, tab.place.clone(), document.item.clone());
        match command {
            // Out of the document is into its folder.
            C::Back | C::Up => {
                let names = vec![item.place.name().to_owned()];
                self.leave_document(program, id, id_of_tab, After::Go(item.place.parent(), names))?;
                Ok(true)
            }
            C::Properties => {
                self.show_properties(program, id, &[item], &here)?;
                Ok(true)
            }
            // These are for the files of a folder, and none is in sight.
            C::Forward
            | C::Copy
            | C::Cut
            | C::Paste
            | C::Trash
            | C::Delete
            | C::Rename
            | C::OpenInTab
            | C::Show(_)
            | C::Retry
            | C::LogIn
            | C::FolderMenu => Ok(true),
            C::Home
            | C::HomeHere
            | C::Location
            | C::ToggleHidden
            | C::ToggleFullPath
            | C::Terminal
            | C::NewTab
            | C::CloseTab
            | C::ReopenTab
            | C::NextTab
            | C::PreviousTab
            | C::NewWindow
            | C::CloseWindow
            | C::SortBy(_)
            | C::NextSort
            | C::MainMenu => Ok(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_that_comes_back_is_done_to_a_file() {
        let plain = Modifiers::default();
        let shift = Modifiers { shift: true, ..plain };
        let ctrl = Modifiers { ctrl: true, ..plain };
        let keys = [
            (Key::Delete, plain),
            (Key::Delete, shift),
            (Key::F(2), plain),
            (Key::Char('v'), ctrl),
            (Key::Char('x'), ctrl),
        ];
        for (key, held) in keys {
            let command = shortcut(key, held).expect("a shortcut");
            assert!(!comes_back(command), "{command:?}");
        }
    }
}
