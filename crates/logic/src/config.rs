//! What the user chose: `~/.config/quoin/quoin.conf`. docs/example.conf explains every key.
//!
//! Strict: an unknown section or key, or a bad value, refuses the whole file and every problem is
//! told, so that no typo is half obeyed.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};

use crate::command::{Command, Placeholder};
use crate::key_file::KeyFile;
use crate::place::Place;
use crate::types::{EXTENSION_MAX, TypeTableBuilder};
use crate::words::split_words;

/// The longest file that is read, in bytes.
pub const CONFIG_MAX: usize = 1 << 20;
/// The weight of the user's own types: more than any pattern of the system's has.
const OWN_WEIGHT: u16 = 1000;
/// The sizes that icons may have, in pixels.
const ICON_SIZES: std::ops::RangeInclusive<u16> = 16..=256;
/// Scripts, unless the file has its own list: extensions and what runs them.
const INTERPRETERS: [(&str, &str); 5] =
    [("sh", "sh"), ("bash", "bash"), ("py", "python3"), ("pl", "perl"), ("rb", "ruby")];
/// What an action's command may leave open.
const FOR_FILES: [Placeholder; 3] = [Placeholder::Folder, Placeholder::File, Placeholder::Files];

/// What a folder's contents are sorted by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortBy {
    #[default]
    Name,
    /// The newest first.
    Modified,
    /// The largest first.
    Size,
}

/// A command that the user added to the menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    pub id: String,
    /// As the menu has it.
    pub name: String,
    /// Types of files: "image/png", "image/*" or "*".
    types: Vec<String>,
    is_for_folders: bool,
    pub command: Command,
    /// What runs instead, there, for files on another machine. Without it the action isn't
    /// offered for them.
    pub remote_command: Option<Command>,
}

impl Action {
    #[must_use]
    pub fn is_for_folders(&self) -> bool {
        self.is_for_folders
    }

    /// Is it for files of this type?
    #[must_use]
    pub fn is_for_type(&self, name: &str) -> bool {
        self.types.iter().any(|pattern| match pattern.strip_suffix('*') {
            Some(start) => name.starts_with(start),
            None => name == pattern,
        })
    }
}

/// Everything that can be chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// Opens a terminal in a folder.
    pub terminal: Command,
    /// Runs something in a terminal.
    pub terminal_run: Command,
    pub shows_hidden: bool,
    /// The window's title is the folder's whole path, and not only its name.
    pub has_full_path_in_title: bool,
    pub sort_by: SortBy,
    /// Of the Icons view, in pixels.
    pub icon_size: u16,
    /// Folders that start in the Icons view.
    pub icon_folders: Vec<Place>,
    /// What runs a script, by its extension in lower case.
    interpreters: HashMap<String, Vec<String>>,
    /// Extensions and their types, before the system's.
    types: Vec<(String, String)>,
    /// In the file's order.
    pub actions: Vec<Action>,
}

impl Default for Config {
    fn default() -> Self {
        let interpreters =
            INTERPRETERS.map(|(extension, program)| (extension.to_owned(), vec![program.into()]));
        Self {
            terminal: Command::default_terminal(),
            terminal_run: Command::default_terminal_run(),
            shows_hidden: false,
            has_full_path_in_title: true,
            sort_by: SortBy::Name,
            icon_size: 48,
            icon_folders: Vec::new(),
            interpreters: interpreters.into(),
            types: Vec::new(),
            actions: Vec::new(),
        }
    }
}

/// Is it an extension as this file has them: with no dot around it, and no '/'?
fn is_extension(text: &str) -> bool {
    (1..=EXTENSION_MAX).contains(&text.len())
        && !text.starts_with('.')
        && !text.ends_with('.')
        && !text.contains('/')
}

/// Is it "*", "type/subtype" or "type/*"?
fn is_type_pattern(text: &str) -> bool {
    text == "*"
        || text.split_once('/').is_some_and(|(kind, rest)| {
            let is_plain = !rest.is_empty() && !rest.contains(['/', '*']);
            !kind.is_empty() && !kind.contains('*') && (rest == "*" || is_plain)
        })
}

/// A file being read, and what is wrong with it.
struct Reader<'a> {
    file: &'a KeyFile,
    config: Config,
    errors: Vec<String>,
}

impl Reader<'_> {
    /// Puts down what is wrong with a key's value.
    fn wrong<T>(&mut self, group: &str, key: &str, value: Result<T, String>) -> Option<T> {
        value.map_err(|error| self.errors.push(format!("[{group}] {key}: {error}"))).ok()
    }

    fn check_keys(&mut self, group: &str, known: &[&str]) {
        for key in self.file.keys(group).filter(|key| !known.contains(key)) {
            self.errors.push(format!("[{group}] unknown key \"{key}\""));
        }
    }

    /// A value that must be there.
    fn text(&mut self, group: &str, key: &str) -> Option<String> {
        let value = self.file.text(group, key).unwrap_or_else(|| Err("it is missing".to_owned()));
        self.wrong(group, key, value)
    }

    /// A value that may be left out, understood by `read`.
    fn chosen<T>(
        &mut self,
        group: &str,
        key: &str,
        read: impl FnOnce(&str) -> Result<T, String>,
    ) -> Option<T> {
        let value = self.file.text(group, key)?;
        self.wrong(group, key, value.and_then(|text| read(&text)))
    }

    fn general(&mut self) {
        /// This section.
        const G: &str = "General";
        self.check_keys(
            G,
            &[
                "Terminal",
                "TerminalRun",
                "ShowHidden",
                "FullPathInTitle",
                "SortBy",
                "IconSize",
                "IconFolders",
            ],
        );
        let terminal = |text: &str| Command::parse(text, &[Placeholder::Folder]);
        if let Some(command) = self.chosen(G, "Terminal", terminal) {
            self.config.terminal = command;
        }
        let terminal_run = |text: &str| {
            let command = Command::parse(text, &[Placeholder::Folder, Placeholder::Run])?;
            if command.uses(Placeholder::Run) {
                Ok(command)
            } else {
                Err("must contain %c (the command to run)".to_owned())
            }
        };
        if let Some(command) = self.chosen(G, "TerminalRun", terminal_run) {
            self.config.terminal_run = command;
        }
        if let Some(shows) = self.chosen(G, "ShowHidden", yes_or_no) {
            self.config.shows_hidden = shows;
        }
        if let Some(has) = self.chosen(G, "FullPathInTitle", yes_or_no) {
            self.config.has_full_path_in_title = has;
        }
        let sort_by = |text: &str| match text {
            "name" => Ok(SortBy::Name),
            "modified" => Ok(SortBy::Modified),
            "size" => Ok(SortBy::Size),
            _ => Err(format!("expected name, modified or size, got \"{text}\"")),
        };
        if let Some(sort_by) = self.chosen(G, "SortBy", sort_by) {
            self.config.sort_by = sort_by;
        }
        let icon_size = |text: &str| {
            let is_number = text.bytes().all(|byte| byte.is_ascii_digit());
            let size = text.parse().ok().filter(|size| is_number && ICON_SIZES.contains(size));
            size.ok_or_else(|| {
                let (least, most) = (ICON_SIZES.start(), ICON_SIZES.end());
                format!("expected a size in pixels from {least} to {most}, got \"{text}\"")
            })
        };
        if let Some(size) = self.chosen(G, "IconSize", icon_size) {
            self.config.icon_size = size;
        }
    }

    /// Absolute paths, or "~" and "~/..." for what is in the home folder.
    fn icon_folders(&mut self, home: &Path) {
        /// Where they are.
        const KEY: (&str, &str) = ("General", "IconFolders");
        let Some(list) = self.file.list(KEY.0, KEY.1) else { return };
        for text in self.wrong(KEY.0, KEY.1, list).unwrap_or_default() {
            let path = match text.strip_prefix('~') {
                Some("") => home.to_owned(),
                Some(rest) if rest.starts_with('/') => home.join(rest.trim_start_matches('/')),
                Some(_) | None => PathBuf::from(&text),
            };
            let place = Place::here(&path).ok_or_else(|| {
                format!("\"{text}\" isn't an absolute path (or one starting with ~/)")
            });
            let place = self.wrong(KEY.0, KEY.1, place);
            self.config.icon_folders.extend(place);
        }
    }

    /// The section replaces the list that is built in.
    fn interpreters(&mut self) {
        /// This section.
        const G: &str = "Interpreters";
        self.config.interpreters.clear();
        let file = self.file;
        for key in file.keys(G) {
            if !is_extension(key) {
                self.errors.push(format!("[{G}] \"{key}\" is not a valid extension"));
                continue;
            }
            let program = |text: &str| {
                let words = split_words(text)?;
                if words.first().is_some_and(String::is_empty) || text.contains('%') {
                    Err("expected a program (and options), no placeholders".to_owned())
                } else {
                    Ok(words)
                }
            };
            if let Some(words) = self.chosen(G, key, program) {
                self.config.interpreters.insert(key.to_ascii_lowercase(), words);
            }
        }
    }

    fn types(&mut self) {
        /// This section.
        const G: &str = "Types";
        // By the same rules that the table will have for them.
        let mut trial = TypeTableBuilder::new();
        let file = self.file;
        for key in file.keys(G) {
            let Some(name) = self.text(G, key) else { continue };
            if is_extension(key) && trial.add(key.as_bytes(), &name, OWN_WEIGHT, false) {
                self.config.types.push((key.to_owned(), name));
            } else {
                self.errors
                    .push(format!("[{G}] {key}={name}: not a valid extension and MIME type"));
            }
        }
    }

    fn action(&mut self, group: &str, id: &str) {
        self.check_keys(group, &["Name", "Types", "Directories", "Command", "RemoteCommand"]);
        if id.is_empty() {
            self.errors.push(format!("[{group}] action needs an id: [Action <id>]"));
            return;
        }
        let command = |text: &str| Command::parse(text, &FOR_FILES);
        let runs = self.text(group, "Command").map(|text| command(&text));
        let runs = runs.and_then(|parsed| self.wrong(group, "Command", parsed));
        let remote_command = self.chosen(group, "RemoteCommand", command);
        let name = self.text(group, "Name");
        let is_for_folders = self.chosen(group, "Directories", yes_or_no).unwrap_or(false);
        let types = self.file.list(group, "Types").unwrap_or_else(|| Ok(Vec::new()));
        let types = self.wrong(group, "Types", types).unwrap_or_default();
        for text in types.iter().filter(|text| !is_type_pattern(text)) {
            self.errors
                .push(format!("[{group}] Types: \"{text}\" is not a MIME type or type/* pattern"));
        }
        if types.is_empty() && !is_for_folders {
            self.errors
                .push(format!("[{group}] matches nothing: give Types and/or Directories=true"));
        }
        let (Some(command), Some(name)) = (runs, name) else { return };
        if name.is_empty() {
            self.errors.push(format!("[{group}] Name is empty"));
            return;
        }
        let id = id.to_owned();
        let action = Action { id, name, types, is_for_folders, command, remote_command };
        self.config.actions.push(action);
    }
}

fn yes_or_no(text: &str) -> Result<bool, String> {
    match text {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(format!("expected true or false, got \"{text}\"")),
    }
}

impl Config {
    /// Reads the file. `home` is the user's home folder.
    ///
    /// # Errors
    /// Everything that is wrong with it; the default is to be used then.
    pub fn parse(data: &[u8], home: &Path) -> Result<Self, Vec<String>> {
        if data.len() > CONFIG_MAX {
            return Err(vec![format!("config file is larger than {CONFIG_MAX} bytes")]);
        }
        let Some(text) = str::from_utf8(data).ok().filter(|text| !text.contains('\0')) else {
            return Err(vec!["config file is not UTF-8 text".to_owned()]);
        };
        let file = KeyFile::parse(text).map_err(|error| vec![error])?;
        let mut reader = Reader { file: &file, config: Self::default(), errors: Vec::new() };
        for group in file.groups() {
            match group {
                "General" => {
                    reader.general();
                    reader.icon_folders(home);
                }
                "Interpreters" => reader.interpreters(),
                "Types" => reader.types(),
                _ => match group.strip_prefix("Action ") {
                    Some(id) => reader.action(group, id),
                    None => reader.errors.push(format!("unknown section [{group}]")),
                },
            }
        }
        if reader.errors.is_empty() { Ok(reader.config) } else { Err(reader.errors) }
    }

    /// What runs this script, or None if its name isn't a script's. The longest extension counts.
    #[must_use]
    pub fn interpreter(&self, name: &OsStr) -> Option<&[String]> {
        let name = name.as_bytes().to_ascii_lowercase();
        let mut rest = name.get(1..)?;
        while let Some(dot) = rest.iter().position(|&byte| byte == b'.') {
            rest = rest.split_at_checked(dot)?.1.get(1..)?;
            if let Some(words) =
                str::from_utf8(rest).ok().and_then(|extension| self.interpreters.get(extension))
            {
                return Some(words);
            }
        }
        None
    }

    /// Adds the user's own types to the table.
    pub fn add_types(&self, table: &mut TypeTableBuilder) {
        for (extension, name) in &self.types {
            // Checked when the file was read.
            let _was_added = table.add(extension.as_bytes(), name, OWN_WEIGHT, false);
        }
    }
}
