//! Finding icons in the desktop's theme (the freedesktop.org icon theme specification). Pictures are
//! PNG only: Quoin's window has no reader for others.

use std::path::{Path, PathBuf};

use logic::KeyFile;

use crate::folders::Folders;
use crate::text;

/// The theme that every icon may fall back to.
const LAST: &str = "hicolor";
/// The group of an `index.theme` that is about all of it.
const THEME: &str = "Icon Theme";
/// Themes that a theme may lead to.
const THEMES_MAX: usize = 32;

/// Which sizes a folder's icons are for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fits {
    Exactly(u32),
    /// They look right scaled within these.
    Between(u32, u32),
}

impl Fits {
    /// How far from what is wanted.
    fn distance(self, wanted: u32) -> u32 {
        let (least, most) = match self {
            Self::Exactly(size) => (size, size),
            Self::Between(least, most) => (least, most),
        };
        least.saturating_sub(wanted).max(wanted.saturating_sub(most))
    }
}

/// One folder of icons in a theme.
#[derive(Debug)]
struct Group {
    folder: String,
    fits: Fits,
}

#[derive(Debug)]
struct Theme {
    /// Where it is: a theme may be spread over several folders.
    places: Vec<PathBuf>,
    groups: Vec<Group>,
}

/// A theme and those that it leads to.
#[derive(Debug)]
pub struct IconTheme {
    themes: Vec<Theme>,
    /// Where icons without a theme are.
    loose: Vec<PathBuf>,
}

/// The number that a key has.
fn number(file: &KeyFile, group: &str, key: &str) -> Option<u32> {
    file.text(group, key)?.ok()?.trim_ascii().parse().ok()
}

fn group_of(file: &KeyFile, folder: String) -> Option<Group> {
    // Twice the pixels for the same size: for screens that Quoin doesn't scale for.
    if number(file, &folder, "Scale").is_some_and(|scale| scale != 1) {
        return None;
    }
    let size = number(file, &folder, "Size")?;
    let kind = file.text(&folder, "Type").and_then(Result::ok);
    let fits = match kind.as_deref().map(str::trim_ascii) {
        Some("Fixed") => Fits::Exactly(size),
        Some("Scalable") => Fits::Between(
            number(file, &folder, "MinSize").unwrap_or(size),
            number(file, &folder, "MaxSize").unwrap_or(size),
        ),
        Some(_) | None => {
            let threshold = number(file, &folder, "Threshold").unwrap_or(2);
            Fits::Between(size.saturating_sub(threshold), size.saturating_add(threshold))
        }
    };
    Some(Group { folder, fits })
}

/// May it be joined to a folder's path? Names come from `.desktop` files and theme lists.
fn is_plain(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\0']) && name != "." && name != ".."
}

impl IconTheme {
    /// The name of the theme that the desktop has icons from, as far as a file says: GTK's own
    /// settings, which desktops write for programs that ask nobody.
    #[must_use]
    pub fn chosen(folders: &Folders) -> Option<String> {
        let file = text(&folders.config.join("gtk-3.0/settings.ini"))?;
        let name = KeyFile::parse(&file).ok()?.text("Settings", "gtk-icon-theme-name")?.ok()?;
        // It becomes part of paths.
        let is_name = !name.is_empty() && !name.starts_with('.') && !name.contains('/');
        is_name.then_some(name)
    }

    /// The theme of this name, with those that it leads to. One that isn't there leaves the last
    /// resort.
    #[must_use]
    pub fn load(name: &str, folders: &Folders) -> Self {
        let mut bases = vec![folders.home.join(".icons")];
        bases.extend(folders.all_data().map(|folder| folder.join("icons")));
        let mut loose = bases.clone();
        loose.push(PathBuf::from("/usr/share/pixmaps"));
        let mut names = vec![name.to_owned()];
        let mut themes = Vec::new();
        let mut at = 0_usize;
        while let Some(name) = names.get(at).cloned() {
            at = at.saturating_add(1);
            let places: Vec<PathBuf> = bases.iter().map(|base| base.join(&name)).collect();
            let index = places.iter().find_map(|place| text(&place.join("index.theme")));
            let file = index.and_then(|index| KeyFile::parse(&index).ok()).unwrap_or_default();
            // GTK's lists have commas where others have semicolons.
            let list = |key: &str| {
                let value = file.text(THEME, key).and_then(Result::ok).unwrap_or_default();
                let parts = value.split([',', ';']).map(str::trim_ascii);
                parts.filter(|part| !part.is_empty()).map(str::to_owned).collect::<Vec<_>>()
            };
            for next in list("Inherits").into_iter().filter(|next| is_plain(next) && next != LAST) {
                if !names.contains(&next) && names.len() < THEMES_MAX {
                    names.push(next);
                }
            }
            // The last resort comes last, whoever asks for it.
            if at == names.len() && !names.iter().any(|name| name == LAST) {
                names.push(LAST.to_owned());
            }
            let folders = list("Directories").into_iter();
            let folders = folders.filter(|folder| !folder.split('/').any(|part| part == ".."));
            let groups = folders.filter_map(|folder| group_of(&file, folder)).collect();
            let places = places.into_iter().filter(|place| place.is_dir()).collect();
            themes.push(Theme { places, groups });
        }
        Self { themes, loose }
    }

    /// The picture for the first of `names` that there is one for, nearest to `size` pixels. A theme
    /// that has any of them comes before the themes that it leads to, as in GTK.
    #[must_use]
    pub fn find(&self, names: &[&str], size: u32) -> Option<PathBuf> {
        let names = || names.iter().filter(|name| is_plain(name));
        for theme in &self.themes {
            if let Some(found) = names().find_map(|name| theme.find(name, size)) {
                return Some(found);
            }
        }
        let loose = |name: &&str| {
            let file = format!("{name}.png");
            self.loose.iter().map(|folder| folder.join(&file)).find(|path| path.is_file())
        };
        names().find_map(loose)
    }

    /// The picture of an application's `Icon`: a theme's name, a path, or as older ones have it a
    /// name with an extension.
    #[must_use]
    pub fn find_for_app(&self, icon: &str, size: u32) -> Option<PathBuf> {
        let path = Path::new(icon);
        if path.is_absolute() {
            let is_png = path.extension().is_some_and(|end| end.eq_ignore_ascii_case("png"));
            return (is_png && path.is_file()).then(|| path.to_owned());
        }
        self.find(&[icon, icon.strip_suffix(".png").unwrap_or(icon)], size)
    }
}

impl Theme {
    fn find(&self, name: &str, size: u32) -> Option<PathBuf> {
        let file = format!("{name}.png");
        let mut groups: Vec<&Group> = self.groups.iter().collect();
        // The nearest; of two as near, the one that came first.
        groups.sort_by_key(|group| group.fits.distance(size));
        groups.into_iter().find_map(|group| {
            let paths = self.places.iter().map(|place| place.join(&group.folder).join(&file));
            paths.into_iter().find(|path| path.is_file())
        })
    }
}
