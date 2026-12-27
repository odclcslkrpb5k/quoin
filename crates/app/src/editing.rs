//! Files of other machines that are open here: fetched, opened as copies, and saved back by
//! `client::Edits`, which this shows.

use std::ffi::OsString;
use std::ops::Add as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use client::{Done, EditNews, Edited, Edits, Opener, Patience, Report, Saving, Settle, Task};
use desktop::{App, Note, Notifier};
use fs::WallTime;
use logic::{Item, Place};
use paranoid_ui::{Dialog, KeepAlive, Menu, MenuItem, Moment, Program, UiError, Window, WindowId};

use crate::jobs::Work;
use crate::message::Message;
use crate::naming::show_error;
use crate::quoin::Quoin;

/// Files that are on their way here.
#[derive(Debug)]
pub(crate) struct Fetching {
    /// The window that they were opened in.
    owner: WindowId,
    items: Vec<Item>,
    /// None: for each the one that opens its type.
    app: Option<Arc<App>>,
    /// Where each goes.
    folders: Vec<PathBuf>,
    /// What the user did to open them: the programs' windows are the answer.
    moment: Option<Moment>,
}

/// The copies that are watched, and what is said of them.
#[derive(Debug, Default)]
pub(crate) struct Editing {
    /// None if they can't be watched: then copies are only for reading.
    pub(crate) edits: Option<Edits>,
    notifier: Option<Notifier>,
    pub(crate) fetching: std::collections::BTreeMap<Work, Fetching>,
    /// The last thing that happened to one, for the status line of every window.
    pub(crate) said: String,
    /// It needs no answer and goes by itself after a while.
    pub(crate) is_passing: bool,
    /// While any is watched, the program goes on without windows.
    keep: Option<KeepAlive>,
    /// Says that it goes on.
    notice: Option<WindowId>,
    /// What an earlier Quoin left, until the user has said what to do.
    unsent: Vec<Edited>,
    /// Is there a window with files, as the watcher knows it?
    has_windows: bool,
}

fn basename(program: &str) -> Option<OsString> {
    Path::new(program).file_name().map(OsString::from)
}

/// The application that a copy goes to.
fn opener(app: Option<&Arc<App>>) -> Opener {
    Opener {
        name: app.map(|app| app.name.clone()).unwrap_or_default(),
        program: app.and_then(|app| basename(app.program())),
        is_drop: false,
    }
}

/// The copy of an item, as an item of this machine.
fn copy_of(item: &Item, path: &Path) -> Option<Item> {
    Some(Item { place: Place::here(path)?, ..item.clone() })
}

/// "notes.txt from ws", or "3 files from ws".
fn describe(items: &[Item]) -> String {
    let host = items.first().and_then(|item| item.place.host());
    let host = host.map(logic::Host::as_str).unwrap_or_default();
    match items {
        [item] => format!("{} from {host}", item.shown),
        _ => format!("{} files from {host}", items.len()),
    }
}

impl Editing {
    /// The menu of the copies that are open.
    pub(crate) fn menu(&self) -> Menu<Message> {
        let list = self.edits.as_ref().map(Edits::list).unwrap_or_default();
        if list.is_empty() {
            return Menu::new().item(MenuItem::new("None open", Message::Seen).enabled(false));
        }
        let item = |of: &Edited| MenuItem::new(of.label(), Message::ShowEdited(of.id));
        list.iter().map(item).fold(Menu::new(), Menu::item)
    }
}

impl Quoin {
    /// Watches copies from now on, and what an earlier Quoin left. `bus`: where notifications go.
    pub fn watch_copies(
        &mut self,
        program: &mut Program<Message>,
        patience: Patience,
        bus: Option<PathBuf>,
    ) {
        let proxy = program.proxy();
        let tell = move |news| drop(proxy.send(Message::Edit(Arc::new(news))));
        self.editing.edits = Edits::start(&self.tools, patience, tell).ok();
        self.editing.notifier = bus.and_then(|bus| Notifier::new(bus).ok());
        self.editing.has_windows = false;
        self.count_windows();
    }

    /// Tells the watcher when the first window with files opens, and when the last one closes.
    pub(crate) fn count_windows(&mut self) {
        let has_windows = !self.windows.is_empty();
        if let Some(edits) = &self.editing.edits
            && has_windows != self.editing.has_windows
        {
            edits.set_windows(has_windows);
            self.editing.has_windows = has_windows;
        }
    }

    /// Opens files with an application, or each with the one for its type. Those of another machine
    /// are fetched first.
    pub(crate) fn open_files(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        app: Option<&Arc<App>>,
        items: &[Item],
    ) -> Result<(), UiError> {
        let (far, here): (Vec<Item>, Vec<Item>) =
            items.iter().cloned().partition(|item| item.place.host().is_some());
        let mut here: Vec<_> = here.into_iter().map(|item| (item, None)).collect();
        let apps = self.applications();
        // One that is open already is opened again: two copies would overwrite each other there.
        let mut wanted = Vec::new();
        for item in far {
            let app = app.cloned().or_else(|| apps.default_for(&item.type_name));
            let again = |edits: &Edits| edits.open_again(&item.place, opener(app.as_ref()));
            let copy = self.editing.edits.as_ref().and_then(again);
            match copy.and_then(|(id, copy)| Some((copy_of(&item, &copy)?, Some(id)))) {
                Some(copy) => here.push(copy),
                None => wanted.push(item),
            }
        }
        let moment = program.moment();
        self.start_apps(program, id, app, here.into_iter(), moment)?;
        if wanted.is_empty() { Ok(()) } else { self.fetch(program, id, app, wanted) }
    }

    /// Starts the applications for files of this machine. Those that are watched have a number.
    fn start_apps(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        app: Option<&Arc<App>>,
        files: impl Iterator<Item = (Item, Option<u64>)>,
        moment: Option<Moment>,
    ) -> Result<(), UiError> {
        let apps = self.applications();
        let mut groups: Vec<(Arc<App>, Vec<Item>, Vec<u64>)> = Vec::new();
        for (item, number) in files {
            let chosen = app.cloned().or_else(|| apps.default_for(&item.type_name));
            let Some(chosen) = chosen else {
                let text = format!("No application is set to open “{}”", item.shown);
                self.say(program, id, text)?;
                continue;
            };
            let at = groups.iter().position(|(app, ..)| app.id == chosen.id);
            if let Some((_, items, numbers)) = at.and_then(|at| groups.get_mut(at)) {
                items.push(item);
                numbers.extend(number);
            } else {
                groups.push((chosen, vec![item], number.into_iter().collect()));
            }
        }
        for (app, items, numbers) in groups {
            Self::launch(program, id, app, items.into(), numbers.into(), moment);
        }
        Ok(())
    }

    fn fetch(
        &mut self,
        program: &mut Program<Message>,
        owner: WindowId,
        app: Option<&Arc<App>>,
        items: Vec<Item>,
    ) -> Result<(), UiError> {
        let Some(edits) = &self.editing.edits else {
            return self.say(program, owner, "Files of other machines can't be opened now");
        };
        let mut folders = Vec::new();
        for _ in &items {
            match edits.new_folder() {
                Ok(folder) => folders.push(folder),
                Err(error) => {
                    remove_empty(&folders);
                    return show_error(program, owner, "Couldn't open", &error.text);
                }
            }
        }
        let places = items.iter().map(|item| item.place.clone());
        let task = Task::Fetch(places.zip(folders.iter().cloned()).collect());
        self.announce(program, format!("Downloading {}…", describe(&items)))?;
        let moment = program.moment();
        let work = self.start_job(program, owner, task, None);
        let fetching = Fetching { owner, items, app: app.cloned(), folders, moment };
        self.editing.fetching.insert(work, fetching);
        Ok(())
    }

    /// Opens what a job has fetched.
    pub(crate) fn fetched(
        &mut self,
        program: &mut Program<Message>,
        work: Work,
        done: &Done,
    ) -> Result<(), UiError> {
        let Some(fetching) = self.editing.fetching.remove(&work) else { return Ok(()) };
        // What got nothing goes again. The job has said why.
        remove_empty(&fetching.folders);
        let what = describe(&fetching.items);
        if done.fetched.is_empty() {
            return self.announce(program, format!("Couldn't open {what}"));
        }
        if !program.is_open(fetching.owner) {
            // Whoever wanted them has gone.
            return self.announce(program, format!("Not opened: {what}"));
        }
        let apps = self.applications();
        let mut copies = Vec::new();
        for fetched in &done.fetched {
            let Some(item) = fetching.items.get(fetched.index) else { continue };
            let app = fetching.app.clone().or_else(|| apps.default_for(&item.type_name));
            let opener = opener(app.as_ref());
            let edits = self.editing.edits.as_ref();
            let number = edits.and_then(|edits| edits.watch(&item.place, fetched, opener));
            copies.extend(copy_of(item, &fetched.here).map(|copy| (copy, number)));
        }
        let Fetching { owner, app, moment, .. } = fetching;
        self.start_apps(program, owner, app.as_ref(), copies.into_iter(), moment)?;
        self.mention(program, format!("Opened {what}"))
    }

    /// Shows in every window what has happened to a file that is open.
    pub(crate) fn announce(
        &mut self,
        program: &mut Program<Message>,
        text: String,
    ) -> Result<(), UiError> {
        self.tell_all(program, text, false)
    }

    /// The same for what went well and needs no answer: it goes by itself.
    pub(crate) fn mention(
        &mut self,
        program: &mut Program<Message>,
        text: String,
    ) -> Result<(), UiError> {
        self.tell_all(program, text, true)
    }

    /// Something that was mentioned has been there for long enough, unless it is something else by now.
    pub(crate) fn passed(
        &mut self,
        program: &mut Program<Message>,
        text: &str,
    ) -> Result<(), UiError> {
        if self.editing.is_passing && self.editing.said == text {
            return self.tell_all(program, String::new(), false);
        }
        Ok(())
    }

    fn tell_all(
        &mut self,
        program: &mut Program<Message>,
        text: String,
        is_passing: bool,
    ) -> Result<(), UiError> {
        self.editing.said = text;
        self.editing.is_passing = is_passing;
        for (&id, window) in &self.windows {
            if let Some(ui) = program.window(id) {
                window.show_activity(ui, &self.editing.said, is_passing)?;
            }
        }
        Ok(())
    }

    /// Has a tab mark the names that are open.
    pub(crate) fn mark_edited(
        &self,
        program: &mut Program<Message>,
        id: WindowId,
    ) -> Result<(), UiError> {
        let Some(edits) = &self.editing.edits else { return Ok(()) };
        let (Some(window), Some(ui)) = (self.windows.get(&id), program.window(id)) else {
            return Ok(());
        };
        for tab in window.tabs.iter().filter(|tab| tab.place.host().is_some()) {
            let names = edits.names_in(&tab.place);
            ui.update_view(tab.files, |files| files.change(|view, _| view.set_edited(names)))?;
        }
        Ok(())
    }

    pub(crate) fn edit_news(
        &mut self,
        program: &mut Program<Message>,
        news: &EditNews,
    ) -> Result<(), UiError> {
        match news {
            EditNews::Changed => {
                let ids: Vec<WindowId> = self.windows.keys().copied().collect();
                ids.into_iter().try_for_each(|id| self.mark_edited(program, id))?;
                let list = self.editing.edits.as_ref().map(Edits::list).unwrap_or_default();
                if list.is_empty() {
                    self.editing.keep = None;
                    if let Some(notice) = self.editing.notice.take() {
                        program.close(notice);
                    }
                } else if self.editing.keep.is_none() {
                    self.editing.keep = Some(program.keep_alive());
                }
                Ok(())
            }
            EditNews::Saving(file, saving) => self.show_saving(program, file, saving),
            EditNews::Report(file, report) => self.upload_says(program, file, report),
            EditNews::Unsent(files) => self.offer_unsent(program, files),
            EditNews::GoesOn(files) => self.say_it_goes_on(program, files),
        }
    }

    fn show_saving(
        &mut self,
        program: &mut Program<Message>,
        file: &Edited,
        saving: &Saving,
    ) -> Result<(), UiError> {
        // Without the seconds.
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let now = now.ok().and_then(|now| i64::try_from(now.as_secs()).ok());
        let now =
            now.and_then(WallTime::at).map(|now| format!("{:02}:{:02}", now.hour, now.minute));
        self.announce(program, saving.status(file, &now.unwrap_or_default()))?;
        let Some(notice) = saving.notice(file) else { return Ok(()) };
        if let Saving::Refused(_) = saving {
            show_error(program, self.some_window(), "Not uploaded", &notice.text)?;
        }
        // In front, the status line is enough.
        if let Some(notifier) =
            self.editing.notifier.as_ref().filter(|_| program.focused().is_none())
        {
            notifier.show(Note {
                key: format!("edit-{}", file.id),
                title: notice.title,
                text: notice.text,
                is_passing: notice.is_passing,
            });
        }
        Ok(())
    }

    fn upload_says(
        &mut self,
        program: &mut Program<Message>,
        file: &Edited,
        report: &Report,
    ) -> Result<(), UiError> {
        let work = Work::Upload(file.id);
        self.note_upload(program, work);
        self.job_says(program, work, report)
    }

    /// Any window with files, for what is about none of them.
    pub(crate) fn some_window(&self) -> Option<WindowId> {
        self.windows.keys().next().copied()
    }

    /// An earlier Quoin ended before these were sent: asks what to do.
    fn offer_unsent(
        &mut self,
        program: &mut Program<Message>,
        files: &[Edited],
    ) -> Result<(), UiError> {
        let heading = match files {
            [] => return Ok(()),
            [_] => "An edited file from another machine was never uploaded".to_owned(),
            _ => {
                format!("{} edited files from other machines were never uploaded", files.len())
            }
        };
        let list: Vec<String> = files
            .iter()
            .map(|file| format!("{} ({})", file.real.shown_name(), file.real))
            .collect();
        let text = list.join("\n").add(
            "\n\nUpload sends each one back, asking first where the file there has changed. Show \
             opens their folders here. Discard keeps them here only.",
        );
        files.clone_into(&mut self.editing.unsent);
        let settle = |how| Message::Settle(how, false);
        let mut window = Window::new("Quoin").on_close(settle(Settle::Later));
        if let Some(owner) = self.some_window() {
            window = window.belongs_to(owner);
        }
        Dialog::new(window, heading, text)
            .button("Discard", settle(Settle::Discard))
            .letter('d')
            .button("Show", Message::Settle(Settle::Later, true))
            .letter('s')
            .default_button("Upload", settle(Settle::Send))
            .letter('u')
            .open(program)
            .map(drop)
    }

    /// The user has said what to do with what was never sent. `is_shown`: opens their folders.
    pub(crate) fn settle(
        &mut self,
        program: &mut Program<Message>,
        dialog: Option<WindowId>,
        how: Settle,
        is_shown: bool,
    ) -> Result<(), UiError> {
        if let Some(dialog) = dialog {
            program.close(dialog);
        }
        let files = std::mem::take(&mut self.editing.unsent);
        if let Some(edits) = &self.editing.edits {
            edits.settle(how);
        }
        if !is_shown {
            return Ok(());
        }
        for folder in files.iter().filter_map(|file| Place::here(file.copy.parent()?)) {
            match self.some_window() {
                Some(id) => self.open_beside(program, id, &folder)?,
                None => self.open(program, &folder, Vec::new())?,
            }
        }
        Ok(())
    }

    fn say_it_goes_on(
        &mut self,
        program: &mut Program<Message>,
        files: &[Edited],
    ) -> Result<(), UiError> {
        let list: Vec<String> = files.iter().map(Edited::label).collect();
        let text = list
            .join("\n")
            .add("\n\nIt stops once those apps have closed and every save is uploaded.");
        if let Some(older) = self.editing.notice.take() {
            program.close(older);
        }
        let heading = "Quoin keeps running to upload your saves";
        let dialog = Dialog::new(Window::new("Quoin"), heading, text);
        self.editing.notice =
            dialog.default_button("OK", Message::Seen).letter('o').open(program)?;
        Ok(())
    }

    /// Goes to the folder that a file which is open came from.
    pub(crate) fn show_edited(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        number: u64,
    ) -> Result<(), UiError> {
        let list = self.editing.edits.as_ref().map(Edits::list).unwrap_or_default();
        let Some(file) = list.into_iter().find(|file| file.id == number) else { return Ok(()) };
        let name = file.asked.name().to_owned();
        self.go_and_select(program, id, &file.asked.parent(), vec![name])
    }
}

/// Takes away the folders that nothing was fetched into. One that has something stays.
fn remove_empty(folders: &[PathBuf]) {
    for folder in folders {
        // What can't be taken away is cleaned up with the old copies.
        drop(std::fs::remove_dir(folder));
    }
}
