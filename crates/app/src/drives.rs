//! Drives, sticks and phones in the window's menu, and what is asked and said about them.

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::path::Path;
use std::sync::Arc;
use std::thread;

use desktop::{Device, DeviceId, DeviceNews, Devices, End, Question, Removal, Reply};
use logic::Place;
use paranoid_ui::{
    Button, Entry, Grid, Id, Label, Menu, MenuItem, Moment, Program, Row, Toggle, UiError, Window,
    WindowId,
};

use crate::documents::Then;
use crate::message::{Message, PathDid};
use crate::naming::show_error;
use crate::quoin::Quoin;

/// The widest a question gets.
const WIDTH: u16 = 400;
/// The width of the fields, in digits.
const COLUMNS: u16 = 28;

/// What can be done with devices. Nothing here blocks.
pub trait Drives: Debug + Send + Sync {
    /// Does something with a device; how it ends is news. False if it is gone or busy.
    fn act(&self, id: DeviceId, act: DriveAct) -> bool;
    fn reply(self: Arc<Self>, id: DeviceId, reply: Reply);
}

impl Drives for Devices {
    fn act(&self, id: DeviceId, act: DriveAct) -> bool {
        match act {
            DriveAct::Open => self.open(id),
            DriveAct::Unmount => self.unmount(id),
            DriveAct::Remove => self.remove(id),
        }
    }

    fn reply(self: Arc<Self>, id: DeviceId, reply: Reply) {
        let answer = move || {
            // If it can't be told, what asked is gone, and the operation ends by that.
            drop(Self::reply(&self, id, &reply));
        };
        drop(thread::Builder::new().name("device answer".to_owned()).spawn(answer));
    }
}

/// What the user does with a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriveAct {
    /// Mounts it if need be, and shows it.
    Open,
    Unmount,
    /// So that it can be unplugged.
    Remove,
}

/// Something that the user wanted done.
#[derive(Debug)]
struct UnderWay {
    /// The window that it was chosen in.
    owner: WindowId,
    act: DriveAct,
    /// The first question answers what the user did.
    moment: Option<Moment>,
}

/// The fields of a question for a password.
#[derive(Clone, Copy, Debug)]
struct Fields {
    user: Option<Id<Entry<Message>>>,
    domain: Option<Id<Entry<Message>>>,
    password: Id<Entry<Message>>,
    keep: Option<Id<Toggle<Message>>>,
}

/// The devices, and what is being done with them.
#[derive(Debug, Default)]
pub(crate) struct Known {
    /// None until the desktop's services have answered, or without them.
    pub(crate) hand: Option<Arc<dyn Drives>>,
    all: Vec<Device>,
    under_way: BTreeMap<DeviceId, UnderWay>,
    /// The windows that ask something, with what is asked.
    asking: BTreeMap<WindowId, (DeviceId, Option<Fields>)>,
}

impl Known {
    /// The menu: the whole file system first, always, and then the devices.
    pub(crate) fn menu(&self) -> Menu<Message> {
        let mut menu = Menu::new();
        if let Some(root) = Place::here(Path::new("/")) {
            let open = MenuItem::new("Open", Message::Path(PathDid::Go(root)));
            menu = menu.item(MenuItem::submenu("File System", Menu::new().item(open)));
        }
        for device in &self.all {
            let item = |label: &str, act| MenuItem::new(label, Message::Drive(device.id, act));
            let mut acts = Menu::new();
            if device.can_open {
                acts = acts.item(item("Open", DriveAct::Open));
            }
            if device.can_unmount {
                acts = acts.item(item("Unmount", DriveAct::Unmount));
            }
            if let Some(removal) = device.removal {
                let label = match removal {
                    Removal::Eject => "Eject",
                    Removal::PowerOff => "Safely Remove",
                };
                acts = acts.item(item(label, DriveAct::Remove));
            }
            let is_mounted = device.root.is_some() || device.can_unmount;
            let suffix = if is_mounted { "" } else { " (not mounted)" };
            menu = menu.item(MenuItem::submenu(format!("{}{suffix}", device.name), acts));
        }
        menu
    }
}

impl Quoin {
    /// Does something with a device that was chosen in a menu.
    pub(crate) fn drive(
        &mut self,
        program: &mut Program<Message>,
        owner: WindowId,
        id: DeviceId,
        act: DriveAct,
    ) -> Result<(), UiError> {
        let Some(hand) = self.drives.hand.clone() else { return Ok(()) };
        // Noted first: it may have ended before this returns.
        if self.drives.under_way.contains_key(&id) {
            return Ok(());
        }
        if act != DriveAct::Open {
            let device = self.drives.all.iter().find(|device| device.id == id);
            let root = device.and_then(|device| Place::here(device.root.as_ref()?));
            let documents = root.map(|root| self.documents_under(&root)).unwrap_or_default();
            if !documents.is_empty() {
                return self.close_documents(program, owner, &documents, Then::Drive(id, act));
            }
        }
        let under_way = UnderWay { owner, act, moment: program.moment() };
        self.drives.under_way.insert(id, under_way);
        if !hand.act(id, act) {
            // Gone since the menu was opened, or being let go by somebody else.
            self.drives.under_way.remove(&id);
        }
        Ok(())
    }

    pub(crate) fn drives_say(
        &mut self,
        program: &mut Program<Message>,
        news: DeviceNews,
    ) -> Result<(), UiError> {
        match news {
            DeviceNews::List(all) => {
                self.drives.all = all;
                Ok(())
            }
            DeviceNews::Leaving(root) => self.leave(program, &root),
            DeviceNews::Ask(id, question) => self.ask_for_drive(program, id, &question),
            DeviceNews::Unask(id) => {
                self.unask(program, id);
                Ok(())
            }
            DeviceNews::Ended(id, end) => {
                self.unask(program, id);
                let Some(under_way) = self.drives.under_way.remove(&id) else { return Ok(()) };
                let heading = match under_way.act {
                    DriveAct::Open => "Couldn't open the device",
                    DriveAct::Unmount | DriveAct::Remove => "Couldn't remove the device",
                };
                match end {
                    End::Opened(root) => match Place::here(&root) {
                        Some(place) => self.go_on(program, under_way.owner, &place),
                        None => Ok(()),
                    },
                    End::Gone | End::Told => Ok(()),
                    End::Failed(error) => {
                        show_error(program, under_way.owner, heading, &error.text)
                    }
                }
            }
        }
    }

    /// Goes out of a folder whose device is about to go, in every tab: so it isn't us who keep it
    /// busy.
    fn leave(&mut self, program: &mut Program<Message>, root: &Path) -> Result<(), UiError> {
        let Some(root) = Place::here(root) else { return Ok(()) };
        let inside = |tab: &&crate::window::Tab| tab.place.is_under(&root);
        let mut leaving = Vec::new();
        for (&id, window) in &self.windows {
            leaving.extend(window.tabs.iter().filter(inside).map(|tab| (id, tab.id)));
        }
        let outside = root.parent();
        leaving.into_iter().try_for_each(|(id, tab)| self.go_on_in(program, id, tab, &outside))
    }

    /// Closes the question for a device: nobody wants the answer.
    fn unask(&mut self, program: &mut Program<Message>, id: DeviceId) {
        self.drives.asking.retain(|&window, (device, _)| {
            let is_other = *device != id;
            if !is_other {
                program.close(window);
            }
            is_other
        });
    }

    /// A question that was closed without an answer, by whomever, is cancelled: what waits for it
    /// would wait for ever.
    pub(crate) fn cancel_unanswered(&mut self, program: &Program<Message>) {
        let Some(hand) = &self.drives.hand else { return };
        self.drives.asking.retain(|&window, (device, _)| {
            let is_open = program.is_open(window);
            if !is_open {
                Arc::clone(hand).reply(*device, Reply::Cancel);
            }
            is_open
        });
    }

    fn ask_for_drive(
        &mut self,
        program: &mut Program<Message>,
        id: DeviceId,
        question: &Question,
    ) -> Result<(), UiError> {
        self.unask(program, id);
        let under_way = self.drives.under_way.get_mut(&id);
        let owner = under_way.as_ref().map(|under_way| under_way.owner);
        let moment = under_way.and_then(|under_way| under_way.moment.take());
        let opened = match owner {
            Some(owner) => ask(program, owner, moment, question)?,
            None => None,
        };
        if let Some((window, fields)) = opened {
            self.drives.asking.insert(window, (id, fields));
        } else if let Some(hand) = self.drives.hand.clone() {
            // The window that it was for is closed.
            hand.reply(id, Reply::Cancel);
        }
        Ok(())
    }

    /// The question in window `id` was answered: with the nth choice, or with what is typed.
    pub(crate) fn drive_answered(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        choice: usize,
    ) -> Result<(), UiError> {
        let Some(&(device, fields)) = self.drives.asking.get(&id) else { return Ok(()) };
        let Some(ui) = program.window(id) else { return Ok(()) };
        let reply = match fields {
            None => Reply::Choice(choice),
            Some(fields) => {
                let text = |field: Option<Id<Entry<Message>>>| match field {
                    Some(field) => Ok(ui.get(field)?.text().to_owned()),
                    None => Ok(String::new()),
                };
                let is_kept = fields.keep.map(|keep| ui.get(keep).map(Toggle::is_on));
                Reply::Password {
                    user: text(fields.user)?,
                    domain: text(fields.domain)?,
                    password: text(Some(fields.password))?,
                    is_kept: is_kept.transpose()?.unwrap_or_default(),
                }
            }
        };
        self.drives.asking.remove(&id);
        program.close(id);
        if let Some(hand) = self.drives.hand.clone() {
            hand.reply(device, reply);
        }
        Ok(())
    }
}

/// Opens the window for a question. None if the one that it is for is closed.
fn ask(
    program: &mut Program<Message>,
    owner: WindowId,
    moment: Option<Moment>,
    question: &Question,
) -> Result<Option<(WindowId, Option<Fields>)>, UiError> {
    let title = match question {
        Question::Password { .. } => "Password",
        Question::Choice { .. } => "Device",
    };
    // Whoever closes it: then it is cancelled.
    let window = Window::new(title).follows(owner).modal().fixed().answers(moment);
    program.open(window.on_closed(Message::Seen), |ui| {
        let root = ui.root();
        match question {
            Question::Choice { text, choices } => {
                ui.add(root, Label::new(text).wrap(WIDTH))?;
                let row = ui.add(root, Row::new())?;
                ui.add_expanding(row, Label::default())?;
                for (at, choice) in choices.iter().enumerate() {
                    ui.add(row, Button::new(choice, Message::DriveAnswered(at)))?;
                }
                Ok(None)
            }
            Question::Password { text, user, domain, can_be_kept } => {
                ui.add(root, Label::new(text).wrap(WIDTH))?;
                let grid = ui.add(root, Grid::new(2))?;
                let mut field = |label: &str, value: &str| {
                    ui.add(grid, Label::new(label))?;
                    let entry = Entry::new().columns(COLUMNS).value(value);
                    ui.add(grid, entry)
                };
                let user = user.as_ref().map(|user| field("User", user)).transpose()?;
                let domain = domain.as_ref().map(|domain| field("Domain", domain)).transpose()?;
                ui.add(grid, Label::new("Password"))?;
                let password = ui.add(grid, Entry::new().columns(COLUMNS).secret())?;
                let keep = if *can_be_kept {
                    Some(ui.add(root, Toggle::check("Remember the password").letter('r'))?)
                } else {
                    None
                };
                let row = ui.add(root, Row::new())?;
                ui.add_expanding(row, Label::default())?;
                ui.add(row, Button::new("Cancel", Message::Seen).letter('c').closes())?;
                let go = Button::new("Connect", Message::DriveAnswered(0)).letter('n');
                let go = ui.add(row, go)?;
                ui.set_default(go)?;
                ui.focus(user.unwrap_or(password))?;
                Ok(Some(Fields { user, domain, password, keep }))
            }
        }
    })
}
