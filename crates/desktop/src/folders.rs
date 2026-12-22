//! Where the desktop keeps what (the XDG base directories), and the user's language.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// The desktop's folders, in the order in which they count. All absolute.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folders {
    pub home: PathBuf,
    pub config: PathBuf,
    pub data: PathBuf,
    pub cache: PathBuf,
    pub state: PathBuf,
    /// The system's, after the user's own.
    pub system_config: Vec<PathBuf>,
    pub system_data: Vec<PathBuf>,
    /// Where programs are.
    pub programs: Vec<PathBuf>,
    /// The desktop's names, most exact first, such as "XFCE".
    pub desktops: Vec<String>,
    /// The user's languages as they are written in keys: `de_AT`, `de`.
    pub languages: Vec<String>,
}

/// "de_AT.UTF-8@euro" as `de_AT@euro`, `de_AT`, `de@euro`, `de`.
fn variants(locale: &str) -> Vec<String> {
    let (rest, modifier) = match locale.split_once('@') {
        Some((rest, modifier)) => (rest, Some(modifier)),
        None => (locale, None),
    };
    let rest = rest.split('.').next().unwrap_or_default();
    let language = rest.split('_').next().unwrap_or_default();
    if matches!(language, "" | "C" | "POSIX") {
        return Vec::new();
    }
    let mut all = Vec::new();
    for name in [rest, language] {
        all.extend(modifier.map(|modifier| format!("{name}@{modifier}")));
        all.push(name.to_owned());
    }
    all.dedup();
    all
}

impl Folders {
    /// As the environment has them. None without a home, which everything else hangs from.
    #[must_use]
    pub fn from_environment(get: &dyn Fn(&str) -> Option<OsString>) -> Option<Self> {
        // The standard has relative ones ignored.
        let one = |name: &str| get(name).map(PathBuf::from).filter(|path| path.is_absolute());
        let home = one("HOME")?;
        let own = |name: &str, default: &str| one(name).unwrap_or_else(|| home.join(default));
        let many = |name: &str, default: &str| {
            let value = get(name).filter(|value| !value.is_empty());
            let value = value.unwrap_or_else(|| default.into());
            let mut all: Vec<PathBuf> = Vec::new();
            for path in std::env::split_paths(&value).filter(|path| path.is_absolute()) {
                if !all.contains(&path) {
                    all.push(path);
                }
            }
            all
        };
        let text = |name: &str| {
            let value = get(name).filter(|value| !value.is_empty());
            value.and_then(|value| value.into_string().ok())
        };
        let locale = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().find_map(text);
        let mut languages = Vec::new();
        if let Some(locale) = locale.filter(|locale| !variants(locale).is_empty()) {
            let wanted = text("LANGUAGE").unwrap_or(locale);
            languages.extend(wanted.split(':').flat_map(variants));
        }
        let desktops = text("XDG_CURRENT_DESKTOP").unwrap_or_default();
        // They become parts of file names.
        let desktops = desktops.split(':').filter(|name| !name.is_empty() && !name.contains('/'));
        Some(Self {
            config: own("XDG_CONFIG_HOME", ".config"),
            data: own("XDG_DATA_HOME", ".local/share"),
            cache: own("XDG_CACHE_HOME", ".cache"),
            state: own("XDG_STATE_HOME", ".local/state"),
            system_config: many("XDG_CONFIG_DIRS", "/etc/xdg"),
            system_data: many("XDG_DATA_DIRS", "/usr/local/share:/usr/share"),
            programs: many("PATH", "/usr/local/bin:/usr/bin:/bin"),
            desktops: desktops.map(str::to_owned).collect(),
            languages,
            home,
        })
    }

    /// The user's data folder and the system's.
    pub(crate) fn all_data(&self) -> impl DoubleEndedIterator<Item = &Path> {
        std::iter::once(&self.data).chain(&self.system_data).map(PathBuf::as_path)
    }

    /// Is there such a program? A path is one itself.
    pub(crate) fn has_program(&self, name: &OsStr) -> bool {
        use std::os::unix::fs::PermissionsExt as _;
        let runs = |path: &Path| {
            let about = path.metadata();
            about.is_ok_and(|about| about.is_file() && about.permissions().mode() & 0o111 != 0)
        };
        if name.is_empty() {
            return false;
        }
        let path = Path::new(name);
        if path.components().count() > 1 || path.is_absolute() {
            return runs(path);
        }
        self.programs.iter().any(|folder| runs(&folder.join(path)))
    }
}
