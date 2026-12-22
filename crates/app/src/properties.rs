//! The window that shows what a file is, and who may do what with it.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use base::{Error, Info, Kind};
use client::{Machines, State, Task};
use details::{Class, Permissions, Right, general};
use fs::WallTime;
use logic::{Item, Place};
use paranoid_ui::{
    Button, Column, Grid, Id, Label, Program, Row, Toggle, Ui, UiError, Window, WindowId,
};

use crate::message::Message;
use crate::quoin::Quoin;

/// The widest a value gets before it is shortened: some 48 letters. All of it is in its tip.
const VALUE_WIDTH: u16 = 340;
const CLASSES: [(Class, &str); 3] =
    [(Class::Owner, "Owner"), (Class::Group, "Group"), (Class::Others, "Others")];
const RIGHTS: [(Right, &str); 3] =
    [(Right::Read, "Read"), (Right::Write, "Write"), (Right::Execute, "Execute")];

/// What was read of a file, with who the user is where it is.
pub type Known = (Info, Option<u32>);

/// Stops the reading when nobody waits for it any more.
#[derive(Debug, Default)]
struct Reading(Arc<AtomicBool>);

impl Drop for Reading {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// The boxes of the permissions, row by row.
type Boxes = Vec<(Class, Right, Id<Toggle<Message>>)>;

#[derive(Clone, Copy, Debug)]
struct Parts {
    /// Says that it is being read, or why it can't be.
    status: Id<Label>,
    /// The fields are in it.
    details: Id<Column>,
    fields: Option<Id<Grid>>,
    /// All about the permissions.
    section: Id<Column>,
    boxes: Id<Grid>,
    octal: Id<Label>,
    note: Id<Label>,
    apply: Id<Button<Message>>,
}

/// An open window.
#[derive(Debug)]
pub(crate) struct Properties {
    place: Place,
    type_name: String,
    parts: Parts,
    toggles: Boxes,
    permissions: Option<Permissions>,
    /// What is read now: an answer to an earlier question is old.
    asked: u64,
    /// Given up with the window.
    reading: Reading,
    fields: Vec<(&'static str, String)>,
    status: String,
}

/// What a Properties window shows, for tests.
#[derive(Clone, Debug)]
pub struct SeenProperties {
    pub fields: Vec<(&'static str, String)>,
    /// Why it can't be read.
    pub status: String,
    pub octal: Option<String>,
    pub can_apply: bool,
    /// Row by row.
    pub toggles: Vec<Id<Toggle<Message>>>,
    /// How often it was read.
    pub asked: u64,
}

/// What is known of a file, wherever it is. Blocks.
fn read(machines: &Machines, place: &Place, is_over: &Arc<AtomicBool>) -> Result<Known, Error> {
    let Some(host) = place.host() else {
        let path = Path::new(OsStr::from_bytes(place.path_there()));
        return Ok((peer::info(path)?, Some(rustix::process::geteuid().as_raw())));
    };
    let connection = machines.connect(host)?;
    let is_over = Arc::clone(is_over);
    let path = Path::new(OsStr::from_bytes(place.path_there()));
    let info = connection.info(path, move || is_over.load(Ordering::Acquire))?;
    let State::Ready(met) = connection.state() else { return Ok((info, None)) };
    Ok((info, Some(met.hello.uid)))
}

fn clock(seconds: i64) -> Option<String> {
    WallTime::at(seconds).map(|time| time.to_string())
}

fn build(ui: &mut Ui<Message>) -> Result<(Parts, Boxes), UiError> {
    let root = ui.root();
    let status = ui.add(root, Label::new("Reading…").wrap(VALUE_WIDTH))?;
    let details = ui.add(root, Column::new())?;
    let section = ui.add(root, Column::new())?;
    ui.add(section, Label::new("Permissions").bold())?;
    let boxes = ui.add(section, Grid::new(4))?;
    ui.add(boxes, Label::default())?;
    for (_, right) in RIGHTS {
        ui.add(boxes, Label::new(right))?;
    }
    let mut toggles = Vec::new();
    for (class, who) in CLASSES {
        ui.add(boxes, Label::new(who))?;
        for (right, what) in RIGHTS {
            let toggle = Toggle::check("").on_change(move |on| Message::Permit(class, right, on));
            let toggle = ui.add(boxes, toggle)?;
            ui.set_tip(toggle, format!("{who}: {what}"))?;
            toggles.push((class, right, toggle));
        }
    }
    let line = ui.add(section, Row::new())?;
    ui.add(line, Label::new("Octal").dim())?;
    let octal = ui.add(line, Label::default().selectable())?;
    let note = ui.add(section, Label::default().dim())?;
    ui.set_visible(section, false)?;
    let row = ui.add(root, Row::new())?;
    ui.add_expanding(row, Label::default())?;
    let close = ui.add(row, Button::new("Close", Message::Seen).letter('c').closes())?;
    let apply = ui.add(row, Button::new("Apply", Message::ApplyPermissions).letter('a'))?;
    ui.set_enabled(apply, false)?;
    ui.focus(close)?;
    let parts = Parts { status, details, fields: None, section, boxes, octal, note, apply };
    Ok((parts, toggles))
}

impl Properties {
    fn show_permissions(&self, ui: &mut Ui<Message>) -> Result<(), UiError> {
        let Some(permissions) = &self.permissions else { return Ok(()) };
        for &(class, right, toggle) in &self.toggles {
            ui.set_on(toggle, permissions.has(class, right))?;
        }
        ui.set_text(self.parts.octal, &permissions.octal())?;
        ui.set_enabled(self.parts.boxes, permissions.locked.is_none())?;
        ui.set_text(self.parts.note, permissions.locked.as_deref().unwrap_or_default())?;
        ui.set_visible(self.parts.note, permissions.locked.is_some())?;
        ui.set_enabled(self.parts.apply, permissions.is_changed())
    }

    fn show(&mut self, ui: &mut Ui<Message>, (info, me): &Known) -> Result<(), UiError> {
        if let Some(fields) = self.parts.fields.take() {
            ui.remove(fields)?;
        }
        let grid = ui.add(self.parts.details, Grid::new(2))?;
        self.parts.fields = Some(grid);
        self.fields.clear();
        for field in general(&self.place, &self.type_name, info).fields {
            let value = field.value.shown(&clock);
            ui.add(grid, Label::new(field.label).dim())?;
            let label = Label::new(&value).shortened(VALUE_WIDTH).selectable();
            let label = ui.add(grid, label)?;
            ui.set_tip(label, value.clone())?;
            self.fields.push((field.label, value));
        }
        ui.set_visible(self.parts.status, false)?;
        ui.set_visible(self.parts.section, true)?;
        self.permissions = Some(Permissions::of(info, *me));
        self.show_permissions(ui)
    }
}

impl Quoin {
    /// What a Properties window shows.
    #[must_use]
    pub fn seen_properties(&self, id: WindowId) -> Option<SeenProperties> {
        let window = self.properties.get(&id)?;
        Some(SeenProperties {
            fields: window.fields.clone(),
            status: window.status.clone(),
            octal: window.permissions.as_ref().map(Permissions::octal),
            can_apply: window.permissions.as_ref().is_some_and(Permissions::is_changed),
            toggles: window.toggles.iter().map(|&(_, _, toggle)| toggle).collect(),
            asked: window.asked,
        })
    }

    /// Shows what the one item is, or the folder if there is none.
    pub(crate) fn show_properties(
        &mut self,
        program: &mut Program<Message>,
        owner: WindowId,
        items: &[Item],
        folder: &Place,
    ) -> Result<(), UiError> {
        let of_folder = Item::folder(folder.clone(), &self.setup.types);
        let item = match items {
            [] => &of_folder,
            [item] => item,
            _ => return self.say(program, owner, "Properties: select one item"),
        };
        let title = format!("{} Properties", item.place.shown_name());
        let opened = program.open(Window::new(title).follows(owner).fixed(), build)?;
        let Some((id, (parts, toggles))) = opened else { return Ok(()) };
        let window = Properties {
            place: item.place.clone(),
            type_name: item.type_name.clone(),
            parts,
            toggles,
            permissions: None,
            asked: 0,
            reading: Reading::default(),
            fields: Vec::new(),
            status: String::new(),
        };
        self.properties.insert(id, window);
        self.read_properties(program, id);
        Ok(())
    }

    /// Reads what a window is about, again if need be.
    pub(crate) fn read_properties(&mut self, program: &mut Program<Message>, id: WindowId) {
        let Some(window) = self.properties.get_mut(&id) else { return };
        let reading = Reading::default();
        let is_over = Arc::clone(&reading.0);
        window.reading = reading;
        window.asked = window.asked.saturating_add(1);
        let (asked, place) = (window.asked, window.place.clone());
        let (machines, proxy) = (Arc::clone(&self.setup.machines), program.proxy());
        let failed = program.proxy();
        let reader = move || {
            let known = Arc::new(read(&machines, &place, &is_over));
            // If the program has ended, nobody wants to know.
            drop(proxy.send(Message::Known { window: id, asked, known }));
        };
        let thread = thread::Builder::new().name("properties".to_owned()).spawn(reader);
        if thread.is_err() {
            let known = Arc::new(Err(Error::new(Kind::Failed, "The system has no room for it")));
            drop(failed.send(Message::Known { window: id, asked, known }));
        }
    }

    pub(crate) fn properties_known(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        asked: u64,
        known: &Result<Known, Error>,
    ) -> Result<(), UiError> {
        let window = self.properties.get_mut(&id).filter(|window| window.asked == asked);
        let (Some(window), Some(ui)) = (window, program.window(id)) else { return Ok(()) };
        match known {
            Ok(known) => window.show(ui, known),
            Err(error) => {
                let text = format!("Can't read details: {}", error.text);
                ui.set_text(window.parts.status, &text)?;
                window.status = text;
                ui.set_visible(window.parts.status, true)
            }
        }
    }

    /// A box was ticked. Nothing changes until that is applied.
    pub(crate) fn permit(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        class: Class,
        right: Right,
        is_allowed: bool,
    ) -> Result<(), UiError> {
        let (Some(window), Some(ui)) = (self.properties.get_mut(&id), program.window(id)) else {
            return Ok(());
        };
        if let Some(permissions) = &mut window.permissions {
            permissions.set(class, right, is_allowed);
        }
        window.show_permissions(ui)
    }

    pub(crate) fn apply_permissions(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
    ) -> Result<(), UiError> {
        let (Some(window), Some(ui)) = (self.properties.get(&id), program.window(id)) else {
            return Ok(());
        };
        let changed = window.permissions.as_ref().filter(|permissions| permissions.is_changed());
        let Some(permissions) = changed else { return Ok(()) };
        ui.set_enabled(window.parts.apply, false)?;
        let task = Task::SetPermissions { what: window.place.clone(), rwx: permissions.bits() };
        // When that has ended, well or not, what the file has now is read.
        self.start_job(program, id, task, None);
        Ok(())
    }
}
