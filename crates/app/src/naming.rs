//! What is asked before a file gets its name, or goes for good.

use std::ffi::{OsStr, OsString};
use std::sync::Arc;

use base::{check_name, numbered_name, to_shown};
use client::{Pasted, Task};
use fs::NewItem;
use logic::{Item, Place};
use paranoid_ui::{Button, Dialog, Entry, Id, Label, Program, Row, UiError, Window, WindowId};

use crate::message::Message;
use crate::quoin::Quoin;

/// How many letters wide the field for a name is, at least and at most.
const COLUMNS: (u16, u16) = (30, 60);
/// How many numbered names are tried before one is suggested that may be taken.
const TRIES: u32 = 10_000;

/// What the name is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    Rename,
    Create(NewItem),
    Save(Pasted),
}

/// A window that asks for a name.
#[derive(Debug)]
pub(crate) struct Naming {
    act: Act,
    /// What gets the name, or the folder in which it will be.
    place: Place,
    field: Id<Entry<Message>>,
    /// What was in the field at first.
    was: String,
    /// The window that it is for.
    owner: WindowId,
}

impl Act {
    fn title(&self) -> &'static str {
        match self {
            Self::Rename => "Rename",
            Self::Create(NewItem::File) => "Create File",
            Self::Create(NewItem::Folder) => "Create Folder",
            Self::Save(_) => "Save Pasted",
        }
    }

    /// The button's text, with its letter, and what is said when that fails.
    fn texts(&self) -> (&'static str, char, &'static str) {
        match self {
            Self::Rename => ("Rename", 'r', "Can't rename"),
            Self::Create(_) => ("Create", 'r', "Can't create"),
            Self::Save(_) => ("Save", 's', "Can't save"),
        }
    }
}

/// The part of a name that typing is to replace: without the extension, if it has one to keep.
fn stem(name: &str) -> &str {
    name.rsplit_once('.').map(|(stem, _)| stem).filter(|stem| !stem.is_empty()).unwrap_or(name)
}

/// Shows that something went wrong, or why it can't be done.
pub(crate) fn show_error(
    program: &mut Program<Message>,
    owner: impl Into<Option<WindowId>>,
    heading: &str,
    text: &str,
) -> Result<(), UiError> {
    let mut window = Window::new(heading);
    if let Some(owner) = owner.into() {
        window = window.belongs_to(owner);
    }
    let dialog = Dialog::new(window, heading, text).default_button("OK", Message::Seen);
    dialog.letter('o').open(program).map(drop)
}

impl Quoin {
    /// Asks for a name, starting from `initial`.
    pub(crate) fn ask_name(
        &mut self,
        program: &mut Program<Message>,
        owner: WindowId,
        act: Act,
        place: Place,
        initial: &OsStr,
    ) -> Result<(), UiError> {
        let was = to_shown(initial.as_encoded_bytes());
        let (least, most) = COLUMNS;
        let letters = u16::try_from(was.chars().count()).unwrap_or(most);
        let columns = letters.saturating_add(5).clamp(least, most);
        let end = match act {
            // Folders have no extension, whatever their names look like.
            Act::Rename | Act::Save(_) => stem(&was).len(),
            Act::Create(_) => was.len(),
        };
        let window = Window::new(act.title()).follows(owner).modal().fixed();
        let opened = program.open(window, |ui| {
            let root = ui.root();
            let field = ui.add(root, Entry::new().value(&was).columns(columns))?;
            let row = ui.add(root, Row::new())?;
            ui.add_expanding(row, Label::default())?;
            ui.add(row, Button::new("Cancel", Message::Seen).letter('c').closes())?;
            let (label, letter, _) = act.texts();
            let button = ui.add(row, Button::new(label, Message::Named).letter(letter))?;
            ui.set_default(button)?;
            ui.focus(field)?;
            ui.select(field, 0..end)?;
            Ok(field)
        })?;
        if let Some((id, field)) = opened {
            self.namings.insert(id, Naming { act, place, field, was, owner });
        }
        Ok(())
    }

    /// The name was typed.
    pub(crate) fn named(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
    ) -> Result<(), UiError> {
        let Some(naming) = self.namings.remove(&id) else { return Ok(()) };
        let Naming { act, place, field, was, owner } = naming;
        let Some(ui) = program.window(id) else { return Ok(()) };
        let text = ui.get(field)?.text().to_owned();
        program.close(id);
        if act == Act::Rename && text == was {
            // Also when the name has bytes that aren't text: what is shown for them isn't its name.
            return Ok(());
        }
        let name = OsString::from(text);
        if let Err(error) = check_name(&name) {
            return show_error(program, owner, act.texts().2, &error.text);
        }
        let task = match act {
            Act::Rename => Task::Rename { what: place, name },
            Act::Create(item) => Task::Create { folder: place, name, item },
            Act::Save(what) => Task::Save { what, name, into: place },
        };
        self.start_job(program, owner, task, None);
        Ok(())
    }

    pub(crate) fn ask_to_rename(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        items: &[Item],
    ) -> Result<(), UiError> {
        let [item] = items else { return Ok(()) };
        self.ask_name(program, id, Act::Rename, item.place.clone(), item.place.name())
    }

    pub(crate) fn ask_to_create(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        folder: &Place,
        item: NewItem,
    ) -> Result<(), UiError> {
        let name = match item {
            NewItem::File => "New File",
            NewItem::Folder => "New Folder",
        };
        let name = self.free_name(program, id, folder, name.into())?;
        self.ask_name(program, id, Act::Create(item), folder.clone(), &name)
    }

    /// `name`, or "name (n)" if the window shows this folder and that has it already. Only a
    /// suggestion: nothing is replaced, whatever has appeared since.
    pub(crate) fn free_name(
        &self,
        program: &mut Program<Message>,
        id: WindowId,
        folder: &Place,
        name: OsString,
    ) -> Result<OsString, UiError> {
        let tab = self.windows.get(&id).and_then(crate::window::FileWindow::active);
        let tab = tab.filter(|tab| tab.place == *folder);
        let (Some(tab), Some(ui)) = (tab, program.window(id)) else { return Ok(name) };
        let shown = ui.view(tab.files)?.view().folder();
        let mut names = (1..TRIES).map(|number| numbered_name(&name, number));
        let is_free = |name: &OsString| shown.find(name).is_none();
        if is_free(&name) {
            return Ok(name);
        }
        Ok(names.find(is_free).unwrap_or(name))
    }

    /// Asks before anything goes for good.
    pub(crate) fn ask_to_delete(
        program: &mut Program<Message>,
        id: WindowId,
        items: &[Item],
    ) -> Result<(), UiError> {
        let heading = match items {
            [] => return Ok(()),
            [item] => format!("Permanently delete “{}”?", item.shown),
            _ => format!("Permanently delete {} items?", items.len()),
        };
        let text = "This can't be undone. They won't go to the trash.";
        let what: Arc<[Place]> = items.iter().map(|item| item.place.clone()).collect();
        let window = Window::new("Delete").follows(id).modal();
        Dialog::new(window, heading, text)
            .default_button("Cancel", Message::Seen)
            .letter('c')
            .button("Delete", Message::Delete { window: id, what })
            .letter('d')
            .open(program)
            .map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extension_stays() {
        assert_eq!(stem("a.txt"), "a");
        assert_eq!(stem("a.tar.gz"), "a.tar");
        assert_eq!(stem("README"), "README");
        assert_eq!(stem(".profile"), ".profile");
    }
}
