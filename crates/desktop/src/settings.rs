//! Reading and writing Quoin's own files, and the desktop's list of types.

use std::path::PathBuf;

use base::Error;
use logic::{Config, Place, TypeTable, TypeTableBuilder, ViewKind, Views};

use crate::folders::Folders;
use crate::read;

fn config_path(folders: &Folders) -> PathBuf {
    folders.config.join("quoin/quoin.conf")
}

fn views_path(folders: &Folders) -> PathBuf {
    folders.state.join("quoin/views.ini")
}

/// The user's settings. Those that hold if there is no file are used too if it is wrong, and then
/// the second part says what is.
#[must_use]
pub fn load_config(folders: &Folders) -> (Config, Vec<String>) {
    let path = config_path(folders);
    let wrong = |why: &str| format!("{}: {why}", path.display());
    match read(&path) {
        Err(error) => (default_config(folders), vec![wrong(&error.text)]),
        Ok(None) => (default_config(folders), Vec::new()),
        Ok(Some(data)) => match Config::parse(&data, &folders.home) {
            Ok(config) => (config, Vec::new()),
            Err(errors) => (default_config(folders), errors),
        },
    }
}

fn default_config(folders: &Folders) -> Config {
    Config::parse(b"", &folders.home).unwrap_or_default()
}

/// The types of files: the desktop's, then what the user's settings say of them. A few milliseconds.
#[must_use]
pub fn load_types(folders: &Folders, config: &Config) -> TypeTable {
    let mut table = TypeTableBuilder::new();
    let data = |folder: &std::path::Path, name: &str| {
        // Without them there are fewer types: nothing to stop for.
        read(&folder.join("mime").join(name)).ok().flatten().unwrap_or_default()
    };
    // Of two patterns that weigh the same the first counts; of two icons the last.
    for folder in folders.all_data() {
        table.add_globs(&data(folder, "globs2"));
    }
    for folder in folders.all_data().rev() {
        table.add_generic_icons(&data(folder, "generic-icons"));
    }
    config.add_types(&mut table);
    table.finish()
}

/// The view that was chosen for each folder.
///
/// # Errors
/// If the file is there and can't be read: every folder shows its default then.
pub fn load_views(folders: &Folders) -> Result<Views, Error> {
    let data = read(&views_path(folders))?.unwrap_or_default();
    Views::parse(&data).map_err(|why| Error::new(base::Kind::InvalidData, why))
}

/// Remembers a folder's view. The file is read again first, so what another window chose meanwhile
/// is kept, and `views` has it too.
///
/// # Errors
/// If the file can't be written. `views` has the choice all the same.
pub fn save_view(
    folders: &Folders,
    views: &mut Views,
    place: &Place,
    kind: Option<ViewKind>,
) -> Result<(), Error> {
    if let Ok(now) = load_views(folders) {
        *views = now;
    }
    views.set(place, kind);
    let path = views_path(folders);
    if let Some(folder) = path.parent() {
        use std::os::unix::fs::DirBuilderExt as _;
        let made = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(folder);
        made.map_err(|why| Error::from_errno(why.raw_os_error().unwrap_or_default()))?;
    }
    fs::write_whole(&path, views.to_text().as_bytes())
}
