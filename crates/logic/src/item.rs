//! What the user acts on: a folder or file as it was when they did, and what opening it means.

use std::ffi::OsString;
use std::os::unix::ffi::OsStrExt as _;

use base::{Entry, EntryKind, Error, to_shown};

use crate::config::Config;
use crate::place::Place;
use crate::types::{TypeId, TypeTable};

/// What it is, as far as opening it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Folder,
    File {
        /// Somebody may run it.
        is_executable: bool,
    },
    /// A device, a pipe, a socket, or a link that leads nowhere.
    Other,
}

/// A folder or file that something is to be done with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub place: Place,
    /// Its name for messages.
    pub shown: String,
    /// The name of its type, such as "image/png".
    pub type_name: String,
    pub kind: ItemKind,
    /// Its extension is one that the configuration has an interpreter for.
    pub is_script: bool,
}

/// What opening does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opening {
    /// Go there.
    Enter,
    /// Run it.
    Run,
    /// Run it in a terminal, so that what it prints is seen.
    RunInTerminal,
    /// Hand it to the application for its type.
    WithApplication,
}

impl Item {
    /// What is in `folder`.
    ///
    /// # Errors
    /// If its name isn't one.
    pub fn new(
        config: &Config,
        types: &TypeTable,
        folder: &Place,
        entry: &Entry,
    ) -> Result<Self, Error> {
        let kind = match entry.kind {
            EntryKind::Folder => ItemKind::Folder,
            EntryKind::File => ItemKind::File { is_executable: entry.is_executable },
            EntryKind::CharDevice
            | EntryKind::BlockDevice
            | EntryKind::Pipe
            | EntryKind::Socket
            | EntryKind::BrokenLink => ItemKind::Other,
        };
        let id = types.of(&entry.name, entry.kind, entry.is_executable);
        Ok(Self {
            place: folder.child(&entry.name)?,
            shown: to_shown(entry.name.as_bytes()),
            type_name: types.name(id).to_owned(),
            kind,
            is_script: kind != ItemKind::Folder && config.interpreter(&entry.name).is_some(),
        })
    }

    /// The folder itself, for what is done to the empty space in it.
    #[must_use]
    pub fn folder(place: Place, types: &TypeTable) -> Self {
        let shown = place.to_string();
        let type_name = types.name(TypeId::FOLDER).to_owned();
        Self { place, shown, type_name, kind: ItemKind::Folder, is_script: false }
    }

    #[must_use]
    pub fn is_folder(&self) -> bool {
        self.kind == ItemKind::Folder
    }

    #[must_use]
    pub fn is_file(&self) -> bool {
        matches!(self.kind, ItemKind::File { .. })
    }

    #[must_use]
    pub fn is_executable(&self) -> bool {
        self.kind == ItemKind::File { is_executable: true }
    }

    /// What opening it does. A script that nobody may run is opened as the text that it is.
    #[must_use]
    pub fn opening(&self) -> Opening {
        match (self.kind, self.is_script) {
            (ItemKind::Folder, _) => Opening::Enter,
            (ItemKind::File { is_executable: true }, true) => Opening::RunInTerminal,
            (ItemKind::File { is_executable: true }, false) => Opening::Run,
            (ItemKind::File { is_executable: false } | ItemKind::Other, _) => {
                Opening::WithApplication
            }
        }
    }

    /// Is running it offered?
    #[must_use]
    pub fn can_run(&self) -> bool {
        self.is_executable() || self.is_script
    }

    /// The arguments that run it: itself, or its interpreter and itself if nobody may run it.
    /// None if it can't be run, or is on another machine: what is there never runs here.
    #[must_use]
    pub fn run_words(&self, config: &Config) -> Option<Vec<OsString>> {
        let path = self.place.as_local()?;
        let mut words = Vec::new();
        if !self.is_executable() {
            words.extend(config.interpreter(self.place.name())?.iter().map(OsString::from));
        }
        words.push(path.into());
        Some(words)
    }
}
