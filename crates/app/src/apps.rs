//! `AppImage`s' own icons and names, for the Icons view. They are asked for when they are first drawn.
//! Until there is an answer, and if there is none, the type's icon and the file's name are shown.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use base::{EntryKind, lock};
use desktop::{AppFile, Folders, Label, Labels};
use logic::{Place, is_app_image};
use paranoid_ui::Image;
use view::Row;

use crate::icons::to_image;

/// How many are remembered: some tens of megabytes of icons. A folder has far fewer, and what is forgotten
/// is asked for again.
const MOST: usize = 4096;

/// The program that reads `AppImage`s.
#[derive(Clone, Debug)]
pub struct AppReader {
    pub path: PathBuf,
    /// Which Quoin this is: another may read more of them.
    pub build: String,
}

impl AppReader {
    /// `QUOIN_APPIMAGE` replaces the quoin-appimage next to this program.
    #[must_use]
    pub fn from_env(build: &str) -> Self {
        let beside_us = || {
            let us = std::env::current_exe().unwrap_or_default();
            us.with_file_name("quoin-appimage")
        };
        let path = std::env::var_os("QUOIN_APPIMAGE").map_or_else(beside_us, PathBuf::from);
        Self { path, build: build.to_owned() }
    }
}

/// What to show for one.
#[derive(Clone, Debug, Default)]
pub(crate) struct AppLook {
    pub(crate) text: Option<Arc<str>>,
    pub(crate) icon: Option<Arc<Image>>,
}

struct Known {
    /// As it was when it was asked about: once it changes, the answer is about another.
    file: AppFile,
    look: AppLook,
}

type All = Mutex<HashMap<PathBuf, Known>>;

pub(crate) struct Apps {
    labels: Labels,
    known: Arc<All>,
}

/// Takes in an answer. False if nobody waits for it any more.
fn hear(known: &All, label: Label) -> bool {
    let icon = label.icon.as_ref().and_then(to_image).map(Arc::new);
    let look = AppLook { text: label.text.map(Arc::from), icon };
    match lock(known).get_mut(&label.file.path) {
        Some(known) if known.file == label.file => {
            known.look = look;
            true
        }
        Some(_) | None => false,
    }
}

impl Apps {
    /// None if there are too many open files: then they look like all others.
    pub(crate) fn new(
        reader: &AppReader,
        folders: &Folders,
        tell: Arc<dyn Fn() + Send + Sync>,
    ) -> Option<Self> {
        let known: Arc<All> = Arc::default();
        let heard = Arc::clone(&known);
        let hear = move |label| {
            if hear(&heard, label) {
                tell();
            }
        };
        let labels = Labels::new(folders, &reader.path, &reader.build, hear).ok()?;
        Some(Self { labels, known })
    }

    /// What to show for a file of `folder`; none if it is no `AppImage` of this machine. All windows have
    /// icons of one size, so `side` is always the same.
    pub(crate) fn look(&self, folder: &Place, row: &Row, side: u16) -> Option<AppLook> {
        let is_one = row.kind == EntryKind::File && !row.is_unreadable;
        if !is_one || !is_app_image(&row.name().to_string_lossy()) {
            return None;
        }
        let path = folder.as_local()?.join(Path::new(row.name()));
        let file = AppFile { path, mtime_ns: row.mtime_ns, size: row.size };
        let mut known = lock(&self.known);
        if let Some(known) = known.get(&file.path).filter(|known| known.file == file) {
            return Some(known.look.clone());
        }
        if known.len() >= MOST {
            known.clear();
        }
        let look = AppLook::default();
        known.insert(file.path.clone(), Known { file: file.clone(), look: look.clone() });
        self.labels.want(file, side.into());
        Some(look)
    }
}
