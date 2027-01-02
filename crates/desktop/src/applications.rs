//! The desktop's applications: what opens a type, and how each is started. The rules are GIO's, so
//! that Quoin opens what every other program of the desktop would (tests/applications.rs asks both).

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use base::{Error, Kind};
use logic::{KeyFile, file_uri, split_words};

use crate::associations::{ByType, Choices, List, choose};
use crate::folders::Folders;
use crate::{read, text};

/// The group of a `.desktop` file that says what it is.
const ENTRY: &str = "Desktop Entry";
/// Where a data folder has them.
const FOLDER: &str = "applications";
/// What `update-desktop-database` collects from the files next to it.
const COLLECTED: &str = "mimeinfo.cache";
const LIST: &str = "mimeapps.list";
/// How deep the folders of `.desktop` files go. GIO has no limit; a link to a folder above would
/// go on until the path is too long.
const DEPTH_MAX: u32 = 8;

/// One application.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "each is a key of its file, yes or no")]
pub struct App {
    /// The name of its file, such as "org.gimp.GIMP.desktop".
    pub id: String,
    /// In the user's language.
    pub name: String,
    /// A theme's icon or a path.
    pub icon: Option<String>,
    /// It is to be offered on this desktop when all are listed. One that isn't can still be the one
    /// that opens a type, even if it is hidden, as in GIO.
    pub is_shown: bool,
    /// Its file says that it was deleted.
    is_hidden: bool,
    words: Vec<String>,
    file: PathBuf,
    folder: Option<PathBuf>,
    needs_terminal: bool,
    /// It tells the desktop when its window is there: `StartupNotify`.
    pub is_announced: bool,
}

/// One start of an application.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    /// The program and its arguments.
    pub command: Vec<OsString>,
    /// Where it wants to run.
    pub folder: Option<PathBuf>,
    /// It has no window of its own.
    pub needs_terminal: bool,
}

/// What a word of a command holds of the files.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Files {
    None,
    /// `%f` or `%u`: one.
    One,
    /// `%F` or `%U` alone in its word: all of them.
    All,
}

/// Reads a word's codes.
fn files_in(word: &str) -> Files {
    if matches!(word, "%F" | "%U") {
        return Files::All;
    }
    let mut letters = word.chars();
    while let Some(letter) = letters.next() {
        // Inside a word there is room for one file only, whichever was meant.
        if letter == '%' && matches!(letters.next(), Some('f' | 'u' | 'F' | 'U')) {
            return Files::One;
        }
    }
    Files::None
}

impl App {
    fn load(folders: &Folders, id: &str, file: &Path) -> Option<Self> {
        let content = KeyFile::parse(&text(file)?).ok()?;
        if content.groups().next() != Some(ENTRY) {
            return None;
        }
        let text = |key: &str| content.text(ENTRY, key)?.ok();
        let is = |key: &str| text(key).is_some_and(|value| value.trim_ascii_end() == "true");
        let list = |key: &str| content.list(ENTRY, key)?.ok();
        if text("Type")? != "Application" {
            return None;
        }
        if text("TryExec").is_some_and(|try_it| !folders.has_program(OsStr::new(&try_it))) {
            return None;
        }
        let words = split_words(&text("Exec")?).ok()?;
        if !words.first().is_some_and(|program| folders.has_program(OsStr::new(program))) {
            return None;
        }
        let own = folders.languages.iter().find_map(|language| text(&format!("Name[{language}]")));
        let is_on = |key: &str| {
            list(key).map(|names| names.iter().any(|name| folders.desktops.contains(name)))
        };
        let is_here = is_on("OnlyShowIn").unwrap_or(true) && !is_on("NotShowIn").unwrap_or(false);
        Some(Self {
            id: id.to_owned(),
            name: own.or_else(|| text("Name")).unwrap_or_else(|| id.to_owned()),
            icon: text("Icon").filter(|icon| !icon.is_empty()),
            is_shown: is_here && !is("NoDisplay") && !is("Hidden"),
            is_hidden: is("Hidden"),
            words,
            file: file.to_owned(),
            folder: text("Path").filter(|path| !path.is_empty()).map(PathBuf::from),
            needs_terminal: is("Terminal"),
            is_announced: is("StartupNotify"),
        })
    }

    /// Its program, for finding out later which process is its own.
    #[must_use]
    pub fn program(&self) -> &str {
        self.words.first().map_or("", String::as_str)
    }

    /// A word with its codes replaced; none if nothing is left of it.
    fn expand(&self, word: &str, file: Option<&Path>) -> Vec<OsString> {
        if word == "%i" {
            let icon = self.icon.iter();
            return icon.flat_map(|icon| [OsString::from("--icon"), icon.into()]).collect();
        }
        // What can only be one word because it was in quotes is a script, for "sh -c" or the like. A
        // shell reads it once more, so what is put in is quoted for that, as GIO does.
        let is_script = word.contains(|c: char| c.is_whitespace() || "|&;<>()$`\"'\\".contains(c));
        let add = |out: &mut OsString, value: &OsStr| {
            if is_script { out.push(quoted(value)) } else { out.push(value) }
        };
        let mut out = OsString::new();
        let mut letters = word.chars();
        while let Some(letter) = letters.next() {
            if letter != '%' {
                out.push(letter.encode_utf8(&mut [0; 4]));
                continue;
            }
            match letters.next() {
                Some('%') => out.push("%"),
                Some('c') => add(&mut out, self.name.as_ref()),
                Some('k') => add(&mut out, self.file.as_ref()),
                Some('f' | 'F') => {
                    if let Some(file) = file {
                        add(&mut out, file.as_os_str());
                    }
                }
                Some('u' | 'U') => {
                    if let Some(file) = file {
                        add(&mut out, file_uri(file).as_ref());
                    }
                }
                // The old ones, which mean nothing any more, and those that never did.
                Some(_) | None => {}
            }
        }
        // A word that was only a code goes with it: an empty argument would be a file named "".
        if out.is_empty() && !word.is_empty() { Vec::new() } else { vec![out] }
    }

    /// How it opens `files`, whose paths are absolute: all at once if it can, or one by one. Without
    /// files, how it just starts.
    #[must_use]
    pub fn launches(&self, files: &[PathBuf]) -> Vec<Launch> {
        let mut words = self.words.clone();
        let kinds: Vec<Files> = words.iter().map(|word| files_in(word)).collect();
        if !files.is_empty() && kinds.iter().all(|&kind| kind == Files::None) {
            // It takes none by its own account, but it was chosen for them.
            words.push("%f".to_owned());
        }
        let takes_all = kinds.contains(&Files::All) && !kinds.contains(&Files::One);
        let turns: Vec<&[PathBuf]> =
            if takes_all || files.is_empty() { vec![files] } else { files.chunks(1).collect() };
        let start = |files: &[PathBuf]| {
            let words = words.iter().flat_map(|word| match word.as_str() {
                "%F" => files.iter().map(OsString::from).collect(),
                "%U" => files.iter().map(|file| file_uri(file).into()).collect(),
                _ => self.expand(word, files.first().map(PathBuf::as_path)),
            });
            Launch {
                command: words.collect(),
                folder: self.folder.clone(),
                needs_terminal: self.needs_terminal,
            }
        };
        turns.into_iter().map(start).collect()
    }
}

/// One word for a shell, whatever is in it.
fn quoted(value: &OsStr) -> OsString {
    let mut out = b"'".to_vec();
    for part in value.as_bytes().split_inclusive(|&byte| byte == b'\'') {
        match part.strip_suffix(b"'") {
            Some(before) => {
                out.extend(before);
                out.extend(br"'\''");
            }
            None => out.extend(part),
        }
    }
    out.push(b'\'');
    OsString::from_vec(out)
}

/// What the desktop knows about types besides their names' patterns.
#[derive(Debug, Default)]
struct Relations {
    /// Other names of a type.
    real: HashMap<String, String>,
    /// The types that a type is a kind of: a C source is a text.
    parents: ByType,
}

impl Relations {
    fn load(folders: &Folders) -> Self {
        let mut all = Self::default();
        for folder in folders.all_data() {
            let pairs = |name: &str| {
                let text = text(&folder.join("mime").join(name)).unwrap_or_default();
                let pairs = text.lines().filter_map(|line| line.split_once(' '));
                pairs.map(|(a, b)| (a.to_owned(), b.trim_ascii().to_owned())).collect::<Vec<_>>()
            };
            for (other, real) in pairs("aliases") {
                all.real.entry(other).or_insert(real);
            }
            for (name, parent) in pairs("subclasses") {
                let parents = all.parents.entry(name).or_default();
                if !parents.contains(&parent) {
                    parents.push(parent);
                }
            }
        }
        all
    }

    fn real(&self, name: &str) -> String {
        self.real.get(name).map_or_else(|| name.to_owned(), Clone::clone)
    }

    /// The type, then what it is a kind of, nearest first.
    fn with_parents(&self, name: &str) -> Vec<String> {
        let mut all = vec![self.real(name)];
        let mut at = 0_usize;
        while let Some(parents) = all.get(at).map(|name| self.parents.get(name)) {
            for parent in parents.into_iter().flatten() {
                let parent = self.real(parent);
                if !all.contains(&parent) {
                    all.push(parent);
                }
            }
            at = at.saturating_add(1);
        }
        all
    }
}

/// An application's files, in the order in which their folders count, and what the first good one
/// says once somebody asked.
#[derive(Debug, Default)]
struct Found {
    files: Vec<PathBuf>,
    /// The first folder that has one, by its place in the order.
    first: usize,
    app: OnceLock<Option<Arc<App>>>,
}

/// All applications and what they open. Each one's file is read when it is asked for the first time.
#[derive(Debug)]
pub struct Applications {
    folders: Folders,
    found: HashMap<String, Found>,
    sources: Vec<Choices>,
    relations: Relations,
}

/// The `.desktop` files under `folder`, by their names. One in a folder has that in its name:
/// "kde/kate.desktop" is "kde-kate.desktop".
fn files_under(folder: &Path, prefix: &str, depth: u32, all: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else { continue };
        let (path, id) = (entry.path(), format!("{prefix}{name}"));
        if name.ends_with(".desktop") {
            all.push((id, path));
        } else if depth < DEPTH_MAX && path.is_dir() {
            files_under(&path, &format!("{id}-"), depth.saturating_add(1), all);
        }
    }
}

impl Applications {
    #[must_use]
    pub fn load(folders: &Folders) -> Self {
        let relations = Relations::load(folders);
        let real = |name: &str| relations.real(name);
        let mut found = HashMap::new();
        let mut sources = Vec::new();
        let mut look = |folder: &Path, has_apps: bool| {
            let mut choices = Choices::default();
            let mut add = |name: &str, list: List| {
                choices.add(&text(&folder.join(name)).unwrap_or_default(), list, &real);
            };
            for desktop in &folders.desktops {
                add(&format!("{}-{LIST}", desktop.to_lowercase()), List::Defaults);
            }
            add(LIST, List::All);
            if has_apps {
                // As it was called before.
                add("defaults.list", List::Defaults);
                add(COLLECTED, List::Collected);
                let mut files = Vec::new();
                files_under(folder, "", 0, &mut files);
                files.sort();
                for (id, file) in files {
                    let first = sources.len();
                    let new = || Found { first, ..Found::default() };
                    found.entry(id).or_insert_with(new).files.push(file);
                }
            }
            sources.push(choices);
        };
        for folder in std::iter::once(&folders.config).chain(&folders.system_config) {
            look(folder, false);
        }
        for folder in folders.all_data() {
            look(&folder.join(FOLDER), true);
        }
        Self { folders: folders.clone(), found, sources, relations }
    }

    /// Adds those for exactly this type to `all`, in order. `refused` are those that a list took away.
    fn add_for<'a>(&'a self, name: &str, all: &mut Vec<&'a String>, refused: &mut Vec<&'a String>) {
        for (at, choices) in self.sources.iter().enumerate() {
            // An application of an earlier folder says itself what it opens; what this folder knows is
            // about another one of the same name.
            let is_hidden = |id: &String| self.found.get(id).is_some_and(|found| found.first < at);
            for id in choices.added.get(name).into_iter().flatten() {
                if !all.contains(&id) && !refused.contains(&id) && !is_hidden(id) {
                    all.push(id);
                }
            }
            for id in choices.removed.get(name).into_iter().flatten() {
                if !all.contains(&id) && !refused.contains(&id) && !is_hidden(id) {
                    refused.push(id);
                }
            }
        }
    }

    /// What opens files of this type, if anything does.
    #[must_use]
    pub fn default_for(&self, name: &str) -> Option<Arc<App>> {
        let mut refused = Vec::new();
        for name in self.relations.with_parents(name) {
            let chosen = self.sources.iter().filter_map(|choices| choices.defaults.get(&name));
            let mut all: Vec<&String> = chosen.flatten().collect();
            self.add_for(&name, &mut all, &mut refused);
            if let Some(app) = all.into_iter().find_map(|id| self.get(id)) {
                return Some(app);
            }
        }
        None
    }

    /// The type, and then what it is a kind of, nearest first. Every text is a plain one in the end, whether
    /// the lists say so or not: that is the specification's rule.
    #[must_use]
    pub fn kinds(&self, name: &str) -> Vec<String> {
        let mut all = self.relations.with_parents(name);
        let plain = self.relations.real("text/plain");
        if name.starts_with("text/") && !all.contains(&plain) {
            all.push(plain);
        }
        all
    }

    /// Those that say or were said to open exactly this type, and not only what it is a kind of.
    #[must_use]
    pub fn recommended_for(&self, name: &str) -> Vec<Arc<App>> {
        let name = self.relations.real(name);
        let mut ids = Vec::new();
        self.add_for(&name, &mut ids, &mut Vec::new());
        let apps = ids.into_iter().filter_map(|id| self.get(id));
        apps.filter(|app| !app.is_hidden).collect()
    }

    #[must_use]
    pub fn get(&self, id: &str) -> Option<Arc<App>> {
        let found = self.found.get(id)?;
        let load =
            || found.files.iter().find_map(|file| App::load(&self.folders, id, file)).map(Arc::new);
        found.app.get_or_init(load).clone()
    }

    /// All that this desktop shows, by name. Reads every one's file: some milliseconds.
    #[must_use]
    pub fn shown(&self) -> Vec<Arc<App>> {
        let all = self.found.keys().filter_map(|id| self.get(id));
        let mut all: Vec<_> = all.filter(|app| app.is_shown).collect();
        all.sort_by_cached_key(|app| (app.name.to_lowercase(), app.id.clone()));
        all
    }

    /// Puts an application first of those for a type, and makes it the one that opens it if
    /// `is_default`. All programs of the desktop will do so. Load them again to see it here.
    ///
    /// # Errors
    /// If the user's list can't be read or written: it is as it was then.
    pub fn choose(&self, app: &App, name: &str, is_default: bool) -> Result<(), Error> {
        // It may be a link into a folder of settings that is kept elsewhere.
        let list = self.folders.config.join(LIST);
        let list = list.canonicalize().unwrap_or(list);
        let old = String::from_utf8(read(&list)?.unwrap_or_default());
        let old = old.map_err(|_bytes| Error::new(Kind::InvalidData, "It isn't text"))?;
        let new = choose(&old, &self.relations.real(name), &app.id, is_default);
        if let Some(folder) = list.parent() {
            std::fs::create_dir_all(folder)
                .map_err(|why| Error::from_errno(why.raw_os_error().unwrap_or_default()))?;
        }
        fs::write_whole(&list, new.as_bytes())
    }
}
