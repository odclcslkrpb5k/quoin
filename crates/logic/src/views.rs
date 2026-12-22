//! The view that was chosen for each folder: `~/.local/state/quoin/views.ini`. A choice there goes
//! before the configuration's `IconFolders`.

use crate::key_file::KeyFile;
use crate::place::Place;
use crate::uri::escape;

/// The file's only group.
const GROUP: &str = "Views";

/// How a folder is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewKind {
    /// Columns of names with small icons.
    Compact,
    /// Rows of large icons with names below.
    Icons,
}

/// The choices that were made.
#[derive(Clone, Debug, Default)]
pub struct Views {
    file: KeyFile,
}

/// A place as a key: escaped, as names may have '=', '[' or a new line in them.
fn key(place: &Place) -> String {
    escape(place.to_string().as_bytes(), b"")
}

impl Views {
    /// Reads the file.
    ///
    /// # Errors
    /// If it isn't one. Nothing but these choices is lost with it.
    pub fn parse(data: &[u8]) -> Result<Self, String> {
        let text = str::from_utf8(data).map_err(|error| format!("it isn't text: {error}"))?;
        KeyFile::parse(text).map(|file| Self { file })
    }

    /// What was chosen for a folder. None for anything that a newer Quoin wrote.
    #[must_use]
    pub fn get(&self, place: &Place) -> Option<ViewKind> {
        match self.file.text(GROUP, &key(place))?.ok()?.as_str() {
            "icons" => Some(ViewKind::Icons),
            "compact" => Some(ViewKind::Compact),
            _ => None,
        }
    }

    /// Chooses, or forgets.
    pub fn set(&mut self, place: &Place, kind: Option<ViewKind>) {
        let key = key(place);
        match kind {
            Some(ViewKind::Icons) => self.file.set_plain(GROUP, &key, "icons"),
            Some(ViewKind::Compact) => self.file.set_plain(GROUP, &key, "compact"),
            None => self.file.remove(GROUP, &key),
        }
    }

    /// The file's text.
    #[must_use]
    pub fn to_text(&self) -> String {
        self.file.to_string()
    }
}
