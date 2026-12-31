//! Files that are dragged out of a window, and into one.
//!
//! Nothing that is dropped is ever moved or copied without asking: a drop onto the wrong folder is
//! how files vanish.
//!
//! Other programs read only files of this machine. So files of another one are fetched as soon as a
//! program asks for them, and what it then saves in its copies goes back, as for files that were
//! opened (editing.rs).

use std::path::PathBuf;
use std::sync::Arc;

use client::{Done, Edits, Fetched, Opener, Task, are_on_one_machine};
use logic::{Clip, Place, format_places, format_uri_list};
use paranoid_ui::{
    Action, Drag, DragEnd, DragOver, Got, Image, Menu, MenuItem, Program, TEXT, UiError, Verdict,
    Wanted, WindowId,
};

use crate::jobs::Work;
use crate::message::Message;
use crate::pasting::{PLACES, URIS, files, paths_text};
use crate::quoin::Quoin;

/// What can be dropped here, best first: files, and then what browsers have of a link or a picture, its
/// address, and text.
pub(crate) const TAKEN: [&str; 5] = [PLACES, URIS, TEXT, "text/plain", "STRING"];
/// More than this in all isn't fetched for another program: it wouldn't wait for so long.
pub(crate) const FETCH_MAX: u64 = 64 << 20;

/// What one drag takes along. Which drag it is, is told by the `Arc` that it is in.
#[derive(Debug, PartialEq, Eq)]
pub struct Dragged {
    pub(crate) places: Vec<Place>,
    /// If they are on another machine: they are only files, and not too much.
    pub(crate) can_be_fetched: bool,
}

/// The drag for these.
pub(crate) fn drag(dragged: Dragged, icon: Option<Image>) -> Drag<Message> {
    let dragged = Arc::new(dragged);
    let label = match dragged.places.as_slice() {
        [place] => place.shown_name(),
        places => format!("{} items", places.len()),
    };
    let places = Clip { is_cut: false, items: dragged.places.clone() };
    let mut drag = Drag::new().format(PLACES, move || format_places(&places).into_bytes());
    let here = dragged.places.iter().map(|place| place.as_local().map(ToOwned::to_owned));
    if let Some(paths) = here.collect::<Option<Vec<PathBuf>>>() {
        drag = drag.format(URIS, move || format_uri_list(&paths).into_bytes());
    } else if dragged.can_be_fetched {
        let dragged = Arc::clone(&dragged);
        let message = move |wanted| Message::DragWanted(Arc::clone(&dragged), wanted);
        drag = drag.later(URIS, message);
    }
    if let Some(icon) = icon {
        drag = drag.icon(icon);
    }
    drag.text(paths_text(&dragged.places))
        .actions(&[Action::Copy, Action::Move, Action::Link, Action::Ask])
        .label(label)
        .on_end(move |end| Message::DragEnded(dragged, end))
}

/// Can what is dragged be dropped here? We ask the user, and tell the other program so if it knows of
/// that.
pub(crate) fn verdict(over: &DragOver) -> Verdict {
    let is_known = TAKEN.iter().any(|&format| over.formats.iter().any(|known| known == format));
    let ours = [Action::Ask, Action::Copy, Action::Move];
    let action = ours.into_iter().find(|action| over.actions.contains(action));
    action.filter(|_| is_known).map_or(Verdict::No, Verdict::Yes)
}

/// How far the copies are.
#[derive(Debug)]
enum Copies {
    Coming(Work),
    /// All are here: what other programs get.
    Ready(Vec<u8>),
    Failed,
}

/// Files of another machine that some program has asked for.
#[derive(Debug)]
pub(crate) struct DragOut {
    dragged: Arc<Dragged>,
    /// The copy of each that is edited here already.
    open: Vec<Option<PathBuf>>,
    /// Where the others go, in the same order.
    folders: Vec<PathBuf>,
    copies: Copies,
    fetched: Vec<Fetched>,
    /// Programs that wait for the copies.
    waiting: Vec<Wanted>,
    /// Some program knows where the copies are.
    is_given: bool,
}

impl DragOut {
    fn answer(&mut self, wanted: Wanted) {
        match &self.copies {
            Copies::Coming(_) => self.waiting.push(wanted),
            Copies::Ready(uris) => {
                wanted.give(Some(uris.clone()));
                self.is_given = true;
            }
            Copies::Failed => wanted.give(None),
        }
    }

    /// The copies in the order of what was dragged; none if one didn't come.
    fn paths(&self) -> Option<Vec<PathBuf>> {
        let mut index = 0_usize;
        let path = |open: &Option<PathBuf>| {
            if open.is_some() {
                return open.clone();
            }
            let fetched = self.fetched.iter().find(|fetched| fetched.index == index);
            index = index.saturating_add(1);
            fetched.map(|fetched| fetched.here.clone())
        };
        self.open.iter().map(path).collect()
    }

    /// Deletes the copies that nobody has.
    fn discard(&self) {
        for folder in &self.folders {
            // What can't be deleted now is deleted with the old copies.
            drop(std::fs::remove_dir_all(folder));
        }
    }
}

impl Quoin {
    /// Another program wants files of another machine.
    pub(crate) fn drag_wanted(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        dragged: &Arc<Dragged>,
        wanted: Wanted,
    ) -> Result<(), UiError> {
        if !self.drags.iter().any(|out| Arc::ptr_eq(&out.dragged, dragged)) {
            let out = self.fetch_dragged(program, id, dragged)?;
            self.drags.push(out);
        }
        if let Some(out) = self.drags.iter_mut().find(|out| Arc::ptr_eq(&out.dragged, dragged)) {
            out.answer(wanted);
        }
        Ok(())
    }

    fn fetch_dragged(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        dragged: &Arc<Dragged>,
    ) -> Result<DragOut, UiError> {
        let edits = self.editing.edits.as_ref();
        let copy =
            |place| edits.and_then(|edits| Some(edits.open_again(place, Opener::default())?.1));
        let mut out = DragOut {
            dragged: Arc::clone(dragged),
            open: dragged.places.iter().map(copy).collect(),
            folders: Vec::new(),
            copies: Copies::Failed,
            fetched: Vec::new(),
            waiting: Vec::new(),
            is_given: false,
        };
        let mut files = Vec::new();
        for (place, open) in dragged.places.iter().zip(&out.open) {
            if open.is_none() {
                let Some(Ok(folder)) = edits.map(Edits::new_folder) else {
                    out.discard();
                    self.announce(program, NOT_FETCHED.to_owned())?;
                    return Ok(out);
                };
                out.folders.push(folder.clone());
                files.push((place.clone(), folder));
            }
        }
        if files.is_empty() {
            out.copies = Copies::Ready(format_uri_list(&out.paths().unwrap_or_default()).into());
            return Ok(out);
        }
        let host = dragged.places.first().and_then(Place::host).map(logic::Host::as_str);
        let what =
            if files.len() == 1 { "a file".into() } else { format!("{} files", files.len()) };
        let said = format!("Downloading {what} from {}…", host.unwrap_or_default());
        self.announce(program, said)?;
        let work = self.start_job(program, id, Task::Fetch(files), None);
        // A window that opens now would be what it is dropped on.
        self.keep_quiet(work);
        out.copies = Copies::Coming(work);
        Ok(out)
    }

    /// A job has ended: maybe one that fetched for a drag.
    pub(crate) fn dragged_fetched(
        &mut self,
        program: &mut Program<Message>,
        work: Work,
        done: &Done,
    ) -> Result<(), UiError> {
        let ours = |out: &mut DragOut| matches!(out.copies, Copies::Coming(job) if job == work);
        let Some(out) = self.drags.iter_mut().find_map(|out| ours(out).then_some(out)) else {
            return Ok(());
        };
        out.fetched.clone_from(&done.fetched);
        if let Some(paths) = out.paths() {
            out.copies = Copies::Ready(format_uri_list(&paths).into());
            for wanted in std::mem::take(&mut out.waiting) {
                out.answer(wanted);
            }
            return Ok(());
        }
        out.copies = Copies::Failed;
        out.waiting.clear();
        out.discard();
        self.announce(program, NOT_FETCHED.to_owned())
    }

    /// A drag out of a window is over.
    pub(crate) fn drag_ended(
        &mut self,
        program: &mut Program<Message>,
        id: Option<WindowId>,
        dragged: &Arc<Dragged>,
        end: DragEnd,
    ) -> Result<(), UiError> {
        let window = id.and_then(|id| Some((self.windows.get(&id)?, program.window(id)?)));
        if let Some((window, ui)) = window {
            for tab in &window.tabs {
                ui.update_view(tab.files, super::files::Files::drag_ended)?;
            }
        }
        let at = self.drags.iter().position(|out| Arc::ptr_eq(&out.dragged, dragged));
        let Some(out) = at.map(|at| self.drags.swap_remove(at)) else { return Ok(()) };
        let is_taken = match end {
            DragEnd::Cancelled | DragEnd::Nowhere | DragEnd::Refused => false,
            DragEnd::Dropped(_) => true,
            DragEnd::Lost { given } => given,
        };
        if !(is_taken && out.is_given) {
            if let Copies::Coming(work) = out.copies {
                // Its folders are still being written to: they are deleted once it has ended.
                self.cancel_job(work);
                self.unwanted.insert(work, out.folders);
            } else {
                out.discard();
            }
            return Ok(());
        }
        let Some(edits) = &self.editing.edits else { return Ok(()) };
        let new = out.dragged.places.iter().zip(&out.open).filter(|(_, open)| open.is_none());
        let new: Vec<&Place> = new.map(|(place, _)| place).collect();
        let mut watched = Vec::new();
        for fetched in &out.fetched {
            let Some(&place) = new.get(fetched.index) else { continue };
            let opener = Opener { is_drop: true, ..Opener::default() };
            if edits.watch(place, fetched, opener).is_some() {
                watched.push(place);
            }
        }
        let host = watched.first().and_then(|place| place.host()).map(logic::Host::as_str);
        let what = match watched.as_slice() {
            [] => return Ok(()),
            [place] => place.shown_name(),
            _ => format!("{} files", watched.len()),
        };
        let host = host.unwrap_or_default();
        self.mention(program, format!("Dropped {what} from {host}: saves there go back"))
    }

    /// A job has ended that fetched what nobody wants any more.
    pub(crate) fn forget_unwanted(&mut self, work: Work) {
        for folder in self.unwanted.remove(&work).unwrap_or_default() {
            // What can't be deleted now is deleted with the old copies.
            drop(std::fs::remove_dir_all(folder));
        }
    }

    /// Something was dropped on a folder: asks what to do, where it was dropped.
    pub(crate) fn dropped(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        into: &Place,
        got: Got,
    ) -> Result<(), UiError> {
        let what = files(&got).items;
        if what.is_empty() {
            // The user is asked for a name before anything happens, so this isn't done unawares.
            return self.make_new(program, id, into.clone(), got, "Can't save what was dropped");
        }
        if what.iter().all(|place| place.is_child_of(into)) {
            return self.say(program, id, "Already in this folder");
        }
        if !are_on_one_machine(&what) {
            return self.say(program, id, "Copy or move from one machine at a time");
        }
        let what: Arc<[Place]> = what.into();
        let choice =
            |is_move| Message::DropChosen { is_move, what: Arc::clone(&what), into: into.clone() };
        let menu = Menu::new()
            .item(MenuItem::new("Move Here", choice(true)))
            .item(MenuItem::new("Copy Here", choice(false)))
            .separator()
            .item(MenuItem::new("Cancel", Message::Seen));
        if let Some(ui) = program.window(id) {
            ui.open_menu(menu);
        }
        Ok(())
    }

    pub(crate) fn drop_chosen(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        is_move: bool,
        what: &[Place],
        into: Place,
    ) {
        let what = what.to_vec();
        let task = if is_move { Task::Move { what, into } } else { Task::Copy { what, into } };
        self.start_job(program, id, task, None);
    }
}

/// When a file couldn't be had for another program, which got none then.
const NOT_FETCHED: &str = "What was dragged couldn't be downloaded";
