//! Files that are shown in a tab, each by a whole application of its own: paranoid-ui's docs/embedding.md.
//!
//! The document belongs to the application, which saves it and asks about it. It lies over the folder of
//! its tab: that stays as it was, and is what "back" shows again. Nothing that the user does there is
//! done to the files of the folder beneath.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base::{Entry, EntryKind};
use desktop::DeviceId;
use logic::{Item, Place};
use paranoid_ui::{
    Application, Button, Column, Dialog, Embed, EmbedFile, EmbedNews, EmbedsClosed, Id, Key, Label,
    Modifiers, Program, Row, Size, TabId, Ui, UiError, Window, WindowId,
};

use crate::drives::DriveAct;
use crate::message::{DocumentDid, Message, TabDid};
use crate::quoin::{Quoin, Setup};
use crate::shortcuts::{Command, shortcut};
use crate::window::Tab;

/// The least room for a document, as for files.
const DOCUMENT_MIN: Size = Size::new(200, 100);

/// An application that can show files in a tab.
#[derive(Clone, Debug)]
pub struct Guest {
    /// What the user calls it.
    pub name: String,
    /// The types of files that it shows: "text/plain", or "text/*" for all of a kind.
    pub types: Vec<String>,
    pub application: Application,
}

impl Guest {
    /// The program that `QUOIN_EMBED` names, for texts. For trying it out: how an installed
    /// application says that it can do this is still to come from the toolkit.
    #[must_use]
    pub fn from_env() -> Option<Self> {
        let program = PathBuf::from(std::env::var_os("QUOIN_EMBED")?);
        let name = program.file_name()?.to_string_lossy().into_owned();
        Some(Self {
            name,
            types: vec!["text/*".to_owned()],
            application: Application::new(program),
        })
    }

    fn shows(&self, type_name: &str) -> bool {
        self.types.iter().any(|wanted| match wanted.strip_suffix('*') {
            Some(kind) => type_name.starts_with(kind),
            None => wanted == type_name,
        })
    }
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Life {
    Well,
    /// It doesn't answer.
    Hangs,
    Ended,
}

/// A file that an application shows in a tab.
#[derive(Debug)]
pub(crate) struct Document {
    /// The file that it shows by now: another one after "Save As".
    pub(crate) item: Item,
    pub(crate) guest: Arc<Guest>,
    /// Everything that is in the tab because of it.
    page: Id<Column>,
    embed: Id<Embed<Message>>,
    trouble: Id<Row>,
    why: Id<Label>,
    again: Id<Button<Message>>,
    end: Id<Button<Message>>,
    /// Something in it would be lost.
    is_unsaved: bool,
    /// For the window, in the application's words, as the next two are.
    pub(crate) title: String,
    status: String,
    /// How much is done, of how much.
    progress: (u64, u64),
    life: Life,
}

impl Document {
    fn build(
        ui: &mut Ui<Message>,
        window: WindowId,
        tab: TabId,
        page: Id<Column>,
        item: Item,
        guest: Arc<Guest>,
    ) -> Result<Self, UiError> {
        let page = ui.add_expanding(page, Column::new())?;
        let trouble = ui.add(page, Row::new())?;
        let why = ui.add_expanding(trouble, Label::default().bold().shortened(0))?;
        let does = |did| Message::Document { window, tab, did };
        let again = Button::new("Open Again", does(DocumentDid::OpenAgain)).letter('o');
        let again = ui.add(trouble, again)?;
        let end = Button::new("End Program…", does(DocumentDid::AskToEnd)).letter('e');
        let end = ui.add(trouble, end)?;
        ui.set_visible(trouble, false)?;
        let tell = move |news| Message::Embedded { window, tab, news };
        let embed = ui.add_embed(page, DOCUMENT_MIN, tell)?;
        let title = item.shown.clone();
        Ok(Self {
            item,
            guest,
            page,
            embed,
            trouble,
            why,
            again,
            end,
            is_unsaved: false,
            title,
            status: String::new(),
            progress: (0, 0),
            life: Life::Well,
        })
    }

    /// Starts the application, or starts it again. `file` may say where in it to begin.
    fn start(&mut self, ui: &mut Ui<Message>, file: Option<EmbedFile>) -> Result<(), UiError> {
        self.status.clear();
        self.is_unsaved = false;
        self.progress = (0, 0);
        let plain = || EmbedFile::new(self.item.place.as_local()?, self.item.type_name.as_str());
        let Some(file) = file.or_else(plain) else { return Ok(()) };
        ui.show_in(self.embed, &self.guest.application, file)?;
        self.set_life(ui, Life::Well)?;
        self.focus(ui)
    }

    pub(crate) fn focus(&self, ui: &mut Ui<Message>) -> Result<(), UiError> {
        ui.focus(self.embed)
    }

    fn set_life(&mut self, ui: &mut Ui<Message>, life: Life) -> Result<(), UiError> {
        self.life = life;
        let can_end = life == Life::Hangs && ui.view(self.embed)?.can_end_program();
        ui.set_visible(self.again, life == Life::Ended)?;
        ui.set_visible(self.end, can_end)?;
        if let Some(text) = self.trouble() {
            ui.set_text(self.why, &text)?;
            ui.set_tip(self.why, text)?;
        }
        ui.set_visible(self.trouble, life != Life::Well)
    }

    /// For its tab. Applications title their windows each in their own way, mostly too long for a tab.
    pub(crate) fn tab_title(&self) -> String {
        let mark = if self.is_unsaved { "*" } else { "" };
        format!("{mark}{}", self.item.shown)
    }

    /// What is said above it, if something is wrong.
    pub(crate) fn trouble(&self) -> Option<String> {
        let (name, file) = (&self.guest.name, &self.item.shown);
        match self.life {
            Life::Well => None,
            Life::Hangs => Some(format!("{name} doesn't answer")),
            Life::Ended => Some(format!("{name} no longer shows “{file}”")),
        }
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

/// Whether a key that the application had no use for is one for the window: where to go, and nothing that
/// is done to a file. The user was in the document, and not among the files.
fn comes_back(command: Command) -> bool {
    use Command as C;
    matches!(command, C::Back | C::Forward | C::Up | C::Home | C::HomeHere | C::Properties)
}

/// A file that an application names, by its name alone: this may not wait for a disk. If it is no file after
/// all, whoever opens it says so, and nothing is ever run.
fn item_at(setup: &Setup, path: &Path) -> Option<Item> {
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
    /// The application that shows this in a tab, if there is one.
    pub(crate) fn guest_for(&self, item: &Item) -> Option<Arc<Guest>> {
        // What is on another machine would be a copy here that nobody takes back.
        let is_one = item.is_file() && item.place.as_local().is_some();
        let guests = self.setup.guests.iter();
        guests.filter(|_| is_one).find(|guest| guest.shows(&item.type_name)).cloned()
    }

    /// Opens items in tabs of their own, and shows the first.
    pub(crate) fn open_in_tabs(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        items: &[Item],
    ) -> Result<(), UiError> {
        let (mut first, mut left_out) = (None, None);
        let mut at = self.windows.get(&id).map_or(0, |window| window.active_at().saturating_add(1));
        for item in items {
            let tab = if item.is_folder() {
                self.open_tab(program, id, &item.place, Vec::new(), false, Some(at))?
            } else if let Some(guest) = self.guest_for(item) {
                self.open_document(program, id, item, guest, at, None)?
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
                let text = format!("No application can show “{}” in a tab", item.shown);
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
        guest: Arc<Guest>,
        at: usize,
        file: Option<EmbedFile>,
    ) -> Result<Option<TabId>, UiError> {
        let names = vec![item.place.name().to_owned()];
        let tab = self.open_tab(program, id, &item.place.parent(), names, false, Some(at))?;
        let Some((tab, ui)) = self.tab_and_ui(program, id, tab) else { return Ok(None) };
        let mut document = Document::build(ui, id, tab.id, tab.page, item.clone(), guest)?;
        ui.set_visible(tab.files, false)?;
        document.start(ui, file)?;
        tab.document = Some(document);
        Ok(Some(tab.id))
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
            if view.is_open() && document.life != Life::Hangs {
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
            for &(id, tab) in documents {
                let Some((shown, ui)) = self.tab_and_ui(program, id, Some(tab)) else { continue };
                let Some(document) = &mut shown.document else { continue };
                // It was given up meanwhile, as it hung.
                if !ui.view(document.embed)?.is_open() {
                    document.set_life(ui, Life::Ended)?;
                }
            }
            // Its application has asked the user, who knows why.
            return self.tab_did(program, id, TabDid::Select(tab));
        }
        match then {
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
        let (name, file) = (document.guest.name.clone(), document.item.shown.clone());
        match news {
            EmbedNews::Title(title) => document.title = title,
            EmbedNews::Status(status) => document.status = status,
            EmbedNews::Progress { done, of } => document.progress = (done, of),
            EmbedNews::Hangs(hangs) => {
                document.set_life(ui, if hangs { Life::Hangs } else { Life::Well })?;
                // The user has asked for it to go already, and it goes without an answer.
                if hangs && ui.view(document.embed)?.is_closing() {
                    ui.update_view(document.embed, Embed::abandon)?;
                }
            }
            // The view says why, in the place of the document.
            EmbedNews::Ended(_) => {
                document.set_life(ui, Life::Ended)?;
                document.status.clear();
                document.progress = (0, 0);
            }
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
        let found =
            item_at(&self.setup, file.path()).and_then(|item| Some((self.guest_for(&item)?, item)));
        let Some((shown, ui)) = self.tab_and_ui(program, id, Some(tab)) else { return Ok(()) };
        let Some(document) = &shown.document else { return Ok(()) };
        // With a no, the application opens it in a window of its own.
        ui.update_view(document.embed, |embed| embed.opened(ask, found.is_some()))?;
        let Some((guest, item)) = found else { return Ok(()) };
        let at = self.windows.get(&id).map_or(0, |window| window.active_at().saturating_add(1));
        let file = file.media(item.type_name.as_str());
        match self.open_document(program, id, &item, guest, at, Some(file))? {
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

    /// The user pressed a button above a document, or in a question about one.
    pub(crate) fn document_did(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        tab: TabId,
        did: DocumentDid,
    ) -> Result<(), UiError> {
        let Some((shown, ui)) = self.tab_and_ui(program, id, Some(tab)) else { return Ok(()) };
        let Some(document) = &mut shown.document else { return Ok(()) };
        match did {
            DocumentDid::OpenAgain => {
                document.start(ui, None)?;
                self.show_window(program, id)
            }
            DocumentDid::AskToEnd => {
                let (others, unsaved) = ui.view(document.embed)?.others();
                let heading = format!("End {}?", document.guest.name);
                let text = end_text(others, unsaved);
                let end = Message::Document { window: id, tab, did: DocumentDid::End };
                Dialog::new(Window::new("End Program").follows(id).modal(), heading, text)
                    .default_button("Cancel", Message::Seen)
                    .letter('c')
                    .button("End Program", end)
                    .letter('e')
                    .open(program)
                    .map(drop)
            }
            // It may have come to itself while the user was thinking.
            DocumentDid::End if document.life != Life::Hangs => Ok(()),
            DocumentDid::End => {
                let is_told = ui.view(document.embed)?.end_program();
                let text = format!("{} couldn't be ended", document.guest.name);
                if is_told { Ok(()) } else { self.say(program, id, text) }
            }
        }
    }
}

/// What is lost by ending a program.
fn end_text(others: u32, unsaved: u32) -> String {
    let all = match others {
        0 => String::new(),
        1 => "It has one other window or tab, which closes too.\n".to_owned(),
        _ => format!("It has {others} other windows and tabs, which close too.\n"),
    };
    let lost = match unsaved {
        0 => "What isn't saved here may be lost.".to_owned(),
        1 => "What isn't saved here, and in one of those, may be lost.".to_owned(),
        _ => format!("What isn't saved here, and in {unsaved} of those, may be lost."),
    };
    all + &lost
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_application_shows_the_types_that_it_names() {
        let types = vec!["text/*".to_owned(), "application/json".to_owned()];
        let guest = Guest { name: "A".to_owned(), types, application: Application::new("/a") };
        for shown in ["text/plain", "text/x-rust", "application/json"] {
            assert!(guest.shows(shown), "{shown}");
        }
        for other in ["texture/plain", "application/json5", "image/png", ""] {
            assert!(!guest.shows(other), "{other}");
        }
    }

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

    #[test]
    fn the_question_says_what_would_be_lost() {
        assert_eq!(end_text(0, 0), "What isn't saved here may be lost.");
        assert!(end_text(3, 2).starts_with("It has 3 other windows and tabs"));
        assert!(end_text(3, 2).contains("in 2 of those"));
    }
}
