//! Opening files, running them, and the user's own actions. Only what is on this machine is ever
//! started here: a file elsewhere with the same path is another file.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base::{Error, Kind};
use desktop::{App, Applications};
use logic::{Action, Command, Config, Host, Item, Place};
use programs::launch;

use crate::ssh::Ssh;

/// An application and what it is to open, all at once.
pub type Together = (Arc<App>, Vec<Item>);

/// Starts programs for the user.
#[derive(Clone, Copy, Debug)]
pub struct Starter<'a> {
    pub config: &'a Config,
    pub apps: &'a Applications,
    pub ssh: &'a Ssh,
    /// The user's home: where a terminal starts that goes to another machine.
    pub home: &'a Path,
    /// What the programs are told besides our own environment, such as which click started them, so
    /// that their windows come to the front.
    pub environment: &'a [(&'a str, &'a OsStr)],
}

fn path_here<'a>(place: &'a Place, shown: &str) -> Result<&'a Path, Error> {
    let elsewhere = || {
        let text = format!("\"{shown}\" is on another machine: not possible there yet");
        Error::new(Kind::NotSupported, text)
    };
    place.as_local().ok_or_else(elsewhere)
}

fn paths_here(items: &[Item]) -> Result<Vec<PathBuf>, Error> {
    items.iter().map(|item| path_here(&item.place, &item.shown).map(Path::to_owned)).collect()
}

impl Starter<'_> {
    /// Gives the number of its process.
    fn start(&self, command: &[OsString], folder: &Path) -> Result<u32, Error> {
        launch(command, folder, self.environment)
    }

    /// Runs `command` in the terminal of the configuration.
    fn in_terminal(&self, command: &[OsString], folder: &Path) -> Result<u32, Error> {
        self.start(&self.config.terminal_run.around(folder, command), folder)
    }

    fn start_all(&self, command: &Command, folder: &Path, files: &[PathBuf]) -> Result<(), Error> {
        command
            .for_files(folder, files)
            .iter()
            .try_for_each(|words| self.start(words, folder).map(drop))
    }

    /// Opens files with an application. Gives the numbers of the processes: one for all files, or for
    /// each.
    ///
    /// # Errors
    /// When one isn't on this machine, or the application can't be started.
    pub fn open_with(&self, app: &App, items: &[Item]) -> Result<Vec<u32>, Error> {
        let files = paths_here(items)?;
        let start = |one: &desktop::Launch| {
            let folder = one.folder.as_deref().unwrap_or(self.home);
            if one.needs_terminal {
                self.in_terminal(&one.command, folder)
            } else {
                self.start(&one.command, folder)
            }
        };
        app.launches(&files).iter().map(start).collect()
    }

    /// The files with the application for the type of each: files of the same one together, so that
    /// five pictures are one viewer and not five.
    ///
    /// # Errors
    /// When one has no application, or isn't on this machine.
    pub fn by_app(&self, items: &[Item]) -> Result<Vec<Together>, Error> {
        let mut by_app: BTreeMap<String, Together> = BTreeMap::new();
        for item in items {
            path_here(&item.place, &item.shown)?;
            let app = self.apps.default_for(&item.type_name).ok_or_else(|| {
                let (name, kind) = (&item.shown, &item.type_name);
                let text = format!("No application is set to open \"{name}\" ({kind})");
                Error::new(Kind::NotFound, text)
            })?;
            let group = by_app.entry(app.id.clone()).or_insert_with(|| (app, Vec::new()));
            group.1.push(item.clone());
        }
        Ok(by_app.into_values().collect())
    }

    /// Opens each file with the application for its type.
    ///
    /// # Errors
    /// When one has no application: then none is opened. And as for [`Self::open_with`].
    pub fn open(&self, items: &[Item]) -> Result<(), Error> {
        self.by_app(items)?.iter().try_for_each(|(app, items)| self.open_with(app, items).map(drop))
    }

    /// Runs a program or a script in `folder`.
    ///
    /// # Errors
    /// When it isn't on this machine, can't be run, or doesn't start.
    pub fn run(&self, item: &Item, is_in_terminal: bool, folder: &Place) -> Result<(), Error> {
        path_here(&item.place, &item.shown)?;
        let folder = path_here(folder, &item.shown)?;
        let words = item.run_words(self.config).ok_or_else(|| {
            Error::new(Kind::NotSupported, format!("{} can't be executed", item.shown))
        })?;
        let start = if is_in_terminal { Self::in_terminal } else { Self::start };
        start(self, &words, folder).map(drop)
    }

    /// Runs an action's command for files here.
    ///
    /// # Errors
    /// When one isn't on this machine, or the command doesn't start.
    pub fn act(&self, action: &Action, items: &[Item], folder: &Place) -> Result<(), Error> {
        let files = paths_here(items)?;
        let folder = path_here(folder, &folder.to_string())?;
        self.start_all(&action.command, folder, &files)
    }

    /// Opens a terminal in a folder. On another machine it is a shell there, through ssh.
    ///
    /// # Errors
    /// When it doesn't start.
    pub fn terminal(&self, folder: &Place) -> Result<(), Error> {
        match (folder.as_local(), folder.host()) {
            (Some(path), _) => self.start_all(&self.config.terminal, path, &[]),
            (None, Some(host)) => self
                .in_terminal(&self.ssh.shell(host, &crate::job::path_there(folder)), self.home)
                .map(drop),
            (None, None) => Err(Error::cancelled()), // it is one or the other
        }
    }

    /// Opens a terminal in which the user can log in to a machine once.
    ///
    /// # Errors
    /// When it doesn't start.
    pub fn log_in(&self, host: &Host) -> Result<(), Error> {
        self.in_terminal(&self.ssh.log_in(host), self.home).map(drop)
    }
}
