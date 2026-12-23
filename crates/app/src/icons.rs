//! The pictures of types of files, found and decoded on other threads: a window never waits for the
//! disk to be drawn.

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::panic::catch_unwind;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;

use base::{Error, lock};
use desktop::{Folders, IconTheme};
use logic::{Pixels, Place, TypeId, TypeTable};
use paranoid_ui::{Image, Size, from_png};
use view::Row;

use crate::apps::{AppLook, AppReader, Apps};

/// For a type that has no picture of its own.
const LAST_RESORT: &str = "text-x-generic";
/// The longest file that is read as an icon. The largest there are have some 100 kB.
const FILE_MAX: u64 = 4 << 20;

/// A type's icon in a size.
type Wanted = (TypeId, u16);

#[derive(Debug)]
enum Kept {
    /// Somebody is looking for it.
    Wanted,
    /// None: there is none.
    Found(Option<Arc<Image>>),
}

/// The theme, and what was found in it.
struct Store {
    name: String,
    /// None until its first use, as it is read from the disk.
    theme: Option<Arc<IconTheme>>,
    kept: HashMap<Wanted, Kept>,
}

struct Finder {
    folders: Folders,
    types: Arc<TypeTable>,
    store: Mutex<Store>,
}

/// The icons that were needed so far.
pub struct Icons {
    finder: Arc<Finder>,
    wants: Sender<Vec<Wanted>>,
    apps: Option<Apps>,
}

impl fmt::Debug for Icons {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Icons").finish_non_exhaustive()
    }
}

/// The part of `whole` out of 255.
fn times(part: u8, whole: u8) -> u32 {
    let product = u32::from(part).saturating_mul(whole.into());
    product.saturating_add(127) / 255
}

/// As `logic` has pictures: a number for each pixel, its colours multiplied by its opacity.
fn to_pixels(image: &Image) -> Option<Pixels> {
    let pixel = |&[red, green, blue, alpha]: &[u8; 4]| {
        u32::from(alpha) << 24
            | times(red, alpha) << 16
            | times(green, alpha) << 8
            | times(blue, alpha)
    };
    let (width, height) = (image.size().w(), image.size().h());
    Some(Pixels {
        width: u32::try_from(width).ok()?,
        height: u32::try_from(height).ok()?,
        pixels: image.pixels().iter().map(pixel).collect(),
    })
}

/// As the toolkit has them.
pub(crate) fn to_image(picture: &Pixels) -> Option<Image> {
    let pixel = |&pixel: &u32| {
        let [alpha, red, green, blue] = pixel.to_be_bytes();
        let whole = |part: u8| {
            let part = u32::from(part).saturating_mul(255);
            let rounded = part.saturating_add(u32::from(alpha / 2));
            let whole = rounded.checked_div(alpha.into()).unwrap_or(0);
            u8::try_from(whole).unwrap_or(u8::MAX)
        };
        [whole(red), whole(green), whole(blue), alpha]
    };
    let size = Size::new(i32::try_from(picture.width).ok()?, i32::try_from(picture.height).ok()?);
    Image::new(size, picture.pixels.iter().map(pixel).collect())
}

/// The picture in a file, in a square of `side` pixels. None if it isn't a PNG that can be read.
fn load(path: &Path, side: u16) -> Option<Image> {
    if fs::metadata(path).ok()?.len() > FILE_MAX {
        return None;
    }
    let file = fs::read(path).ok()?;
    // The decoder isn't ours, and a folder's thread may be the one that is here: if it panics, that
    // costs this icon and not the folder. It has only the bytes, and they are not used again.
    let image = catch_unwind(|| from_png(&file).ok()).ok()??;
    let length = i32::from(side);
    if image.size() == Size::new(length, length) {
        return Some(image);
    }
    to_image(&to_pixels(&image)?.in_square(side.into()))
}

impl Finder {
    /// The theme that holds now. Two threads may both read it at first.
    fn theme(&self) -> Arc<IconTheme> {
        let (name, theme) = {
            let store = lock(&self.store);
            (store.name.clone(), store.theme.clone())
        };
        theme.unwrap_or_else(|| {
            let theme = Arc::new(IconTheme::load(&name, &self.folders));
            let mut store = lock(&self.store);
            if store.name == name {
                store.theme = Some(Arc::clone(&theme));
            }
            theme
        })
    }

    fn find(&self, theme: &IconTheme, (id, side): Wanted) -> Option<Image> {
        let names = [self.types.icon(id), self.types.generic_icon(id), LAST_RESORT];
        load(&theme.find(&names, side.into())?, side)
    }

    /// Finds those that aren't known yet. True if there was one.
    fn find_all(&self, wanted: &[Wanted]) -> bool {
        let mut is_new = false;
        for &want in wanted {
            if matches!(lock(&self.store).kept.get(&want), Some(Kept::Found(_))) {
                continue;
            }
            let theme = self.theme();
            let found = self.find(&theme, want).map(Arc::new);
            let mut store = lock(&self.store);
            // If the theme changed meanwhile, whoever draws asks again.
            if store.theme.as_ref().is_some_and(|now| Arc::ptr_eq(now, &theme)) {
                store.kept.insert(want, Kept::Found(found));
            }
            is_new = true;
        }
        is_new
    }

    fn run(&self, inbox: &Receiver<Vec<Wanted>>, tell: &dyn Fn()) {
        while let Ok(wanted) = inbox.recv() {
            if self.find_all(&wanted) {
                tell();
            }
        }
    }
}

impl Icons {
    /// From the theme of this name. `tell` hears on another thread that some that were wanted are
    /// there.
    ///
    /// # Errors
    /// When there are too many threads.
    pub fn new(
        name: &str,
        folders: &Folders,
        types: Arc<TypeTable>,
        reader: &AppReader,
        tell: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, Error> {
        let finder = Arc::new(Finder {
            folders: folders.clone(),
            types,
            store: Mutex::new(Store { name: name.to_owned(), theme: None, kept: HashMap::new() }),
        });
        let tell: Arc<dyn Fn() + Send + Sync> = Arc::new(tell);
        let apps = Apps::new(reader, folders, Arc::clone(&tell));
        let (wants, inbox) = channel();
        let on_thread = Arc::clone(&finder);
        let started = thread::Builder::new()
            .name("icons".to_owned())
            .spawn(move || on_thread.run(&inbox, &*tell));
        started.map_err(|why| Error::from_errno(why.raw_os_error().unwrap_or_default()))?;
        Ok(Self { finder, wants, apps })
    }

    /// Has all icons come from the theme of this name from now on.
    pub(crate) fn use_theme(&self, name: &str) {
        let mut store = lock(&self.finder.store);
        if store.name != name {
            *store = Store { name: name.to_owned(), theme: None, kept: HashMap::new() };
        }
    }

    /// Finds the icons of these types now. Not for the window's thread.
    pub fn prepare(&self, types: impl IntoIterator<Item = TypeId>, side: u16) {
        let wanted: Vec<Wanted> = types.into_iter().map(|id| (id, side)).collect();
        self.finder.find_all(&wanted);
    }

    /// Has those of these types found that nobody asked for yet.
    pub(crate) fn want(&self, types: impl IntoIterator<Item = TypeId>, side: u16) {
        let mut store = lock(&self.finder.store);
        let mut new = Vec::new();
        for id in types {
            store.kept.entry((id, side)).or_insert_with(|| {
                new.push((id, side));
                Kept::Wanted
            });
        }
        if !new.is_empty() {
            // Its thread ends only with this.
            drop(self.wants.send(new));
        }
    }

    /// What an `AppImage` in `folder` looks like; none for any other file.
    pub(crate) fn app(&self, folder: &Place, row: &Row, side: u16) -> Option<AppLook> {
        self.apps.as_ref()?.look(folder, row, side)
    }

    /// The icon of a type, if it is there by now.
    #[must_use]
    pub fn get(&self, id: TypeId, side: u16) -> Option<Arc<Image>> {
        match lock(&self.finder.store).kept.get(&(id, side)) {
            Some(Kept::Found(image)) => image.clone(),
            Some(Kept::Wanted) | None => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_survive_the_way_there_and_back() {
        let pixels = vec![[255, 0, 0, 255], [10, 200, 30, 255], [255, 255, 255, 128], [0; 4]];
        let image = Image::new(Size::new(2, 2), pixels.clone()).expect("an image");
        let back = to_image(&to_pixels(&image).expect("pixels")).expect("an image");
        assert_eq!(back.pixels(), pixels);
    }
}
