//! Command templates in the configuration, such as `xfce4-terminal --working-directory=%d`.
//!
//! A template is split into arguments once, and no shell ever runs. What stands for a placeholder
//! stays in its own argument, so no file's name can add one. Files are absolute paths, so one
//! called "-rf" arrives as "/folder/-rf", which isn't an option.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::words::split_words;

/// What a template may leave open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placeholder {
    /// `%d`: the folder.
    Folder,
    /// `%f`: a file. The command runs once for each.
    File,
    /// `%F`: every file, an argument each. An argument of its own.
    Files,
    /// `%c`: the command to run in a terminal. An argument of its own.
    Run,
}

impl Placeholder {
    fn from_letter(letter: char) -> Option<Self> {
        match letter {
            'd' => Some(Self::Folder),
            'f' => Some(Self::File),
            'F' => Some(Self::Files),
            'c' => Some(Self::Run),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Piece {
    Text(String),
    Folder,
    File,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Argument {
    Pieces(Vec<Piece>),
    Files,
    Run,
}

impl Argument {
    fn has(&self, wanted: Placeholder) -> bool {
        match (self, wanted) {
            (Self::Pieces(pieces), Placeholder::Folder) => pieces.contains(&Piece::Folder),
            (Self::Pieces(pieces), Placeholder::File) => pieces.contains(&Piece::File),
            (Self::Files, Placeholder::Files) | (Self::Run, Placeholder::Run) => true,
            (Self::Pieces(_) | Self::Files | Self::Run, _) => false,
        }
    }
}

/// A template that was checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    template: String,
    arguments: Vec<Argument>,
}

fn text(text: &str) -> Piece {
    Piece::Text(text.to_owned())
}

fn argument(word: &str, is_program: bool, allowed: &[Placeholder]) -> Result<Argument, String> {
    let mut pieces = Vec::new();
    let mut text = String::new();
    let mut letters = word.chars();
    while let Some(letter) = letters.next() {
        if letter != '%' {
            text.push(letter);
            continue;
        }
        let name = letters.next().unwrap_or(' ');
        if name == '%' {
            text.push('%');
            continue;
        }
        let placeholder = Placeholder::from_letter(name)
            .ok_or_else(|| format!("unknown placeholder \"%{name}\""))?;
        if !allowed.contains(&placeholder) {
            return Err(format!("placeholder %{name} is not allowed here"));
        }
        if is_program {
            return Err("the program name can't be a placeholder".to_owned());
        }
        let whole = |argument| {
            // Itself and its '%', and nothing else.
            if word.chars().count() == 2 {
                Ok(argument)
            } else {
                Err(format!("%{name} must be a whole argument"))
            }
        };
        let piece = match placeholder {
            Placeholder::Folder => Piece::Folder,
            Placeholder::File => Piece::File,
            Placeholder::Files => return whole(Argument::Files),
            Placeholder::Run => return whole(Argument::Run),
        };
        pieces.push(Piece::Text(std::mem::take(&mut text)));
        pieces.push(piece);
    }
    pieces.push(Piece::Text(text));
    Ok(Argument::Pieces(pieces))
}

impl Command {
    /// The terminal that opens in a folder, unless the user chose another.
    pub(crate) fn default_terminal() -> Self {
        let folder = vec![text("--working-directory="), Piece::Folder, text("")];
        Self {
            template: "xfce4-terminal --working-directory=%d".to_owned(),
            arguments: vec![
                Argument::Pieces(vec![text("xfce4-terminal")]),
                Argument::Pieces(folder),
            ],
        }
    }

    /// The terminal that something runs in, unless the user chose another.
    pub(crate) fn default_terminal_run() -> Self {
        let folder = vec![text("--working-directory="), Piece::Folder, text("")];
        Self {
            template: "xfce4-terminal --hold --working-directory=%d -x %c".to_owned(),
            arguments: vec![
                Argument::Pieces(vec![text("xfce4-terminal")]),
                Argument::Pieces(vec![text("--hold")]),
                Argument::Pieces(folder),
                Argument::Pieces(vec![text("-x")]),
                Argument::Run,
            ],
        }
    }

    /// Reads a template in which the placeholders in `allowed` may be used.
    ///
    /// # Errors
    /// Says what is wrong with it.
    pub fn parse(template: &str, allowed: &[Placeholder]) -> Result<Self, String> {
        let words =
            split_words(template).map_err(|error| format!("can't parse command: {error}"))?;
        if words.first().is_some_and(String::is_empty) {
            return Err("empty program name".to_owned());
        }
        let arguments = words
            .iter()
            .enumerate()
            .map(|(at, word)| argument(word, at == 0, allowed))
            .collect::<Result<_, _>>()?;
        let command = Self { template: template.to_owned(), arguments };
        if command.uses(Placeholder::File) && command.uses(Placeholder::Files) {
            return Err("use %f or %F, not both".to_owned());
        }
        Ok(command)
    }

    /// As it was written.
    #[must_use]
    pub fn template(&self) -> &str {
        &self.template
    }

    #[must_use]
    pub fn uses(&self, placeholder: Placeholder) -> bool {
        self.arguments.iter().any(|argument| argument.has(placeholder))
    }

    fn expand(
        &self,
        folder: &Path,
        file: &Path,
        files: &[PathBuf],
        run: &[OsString],
    ) -> Vec<OsString> {
        let mut out = Vec::new();
        for argument in &self.arguments {
            match argument {
                Argument::Files => out.extend(files.iter().map(OsString::from)),
                Argument::Run => out.extend_from_slice(run),
                Argument::Pieces(pieces) => {
                    let mut whole = OsString::new();
                    for piece in pieces {
                        match piece {
                            Piece::Text(text) => whole.push(text),
                            Piece::Folder => whole.push(folder),
                            Piece::File => whole.push(file),
                        }
                    }
                    out.push(whole);
                }
            }
        }
        out
    }

    /// What to run for `files` in `folder`: once for each with `%f`, otherwise once. Paths are to
    /// be absolute.
    #[must_use]
    pub fn for_files(&self, folder: &Path, files: &[PathBuf]) -> Vec<Vec<OsString>> {
        if self.uses(Placeholder::File) {
            files.iter().map(|file| self.expand(folder, file, files, &[])).collect()
        } else {
            vec![self.expand(folder, Path::new(""), files, &[])]
        }
    }

    /// What to run so that `run` runs in it, as a terminal does.
    #[must_use]
    pub fn around(&self, folder: &Path, run: &[OsString]) -> Vec<OsString> {
        self.expand(folder, Path::new(""), &[], run)
    }
}
