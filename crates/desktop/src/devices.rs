//! Drives, sticks and phones: what is there, opening it and letting go of it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use base::{Error, Kind, lock};
use dbus::{Address, Bus, Call, Following, Message, News, Refused, Rule, Value};
use logic::KeyFile;
use programs::{Limits, capture};

use crate::folders::Folders;
use crate::volumes::{Removal, Volume, roots_gone_with, volumes};
use crate::{no_bus, refused, text};

/// What gvfs's volume services speak, and where each has it.
const INTERFACE: &str = "org.gtk.Private.RemoteVolumeMonitor";
/// The one object of each.
const OBJECT: &str = "/org/gtk/Private/RemoteVolumeMonitor";
/// The mounts of gvfs itself.
const TRACKER: &str = "org.gtk.vfs.MountTracker";
const TRACKER_OBJECT: &str = "/org/gtk/vfs/mounttracker";
const TRACKER_SERVICE: &str = "org.gtk.vfs.Daemon";
/// The drives of this machine. Of the services for these there is one per system, and this is it.
const NATIVE: &str = "org.gtk.vfs.UDisks2VolumeMonitor";
/// How long a service has to say what is there. The first question starts it.
const PATIENCE: Duration = Duration::from_secs(25);
/// Changes come in bursts: a stick is a drive, a volume and a mount.
const BURST: Duration = Duration::from_millis(50);
/// How long our own readers have to let go of a folder, so that it isn't us who keep it busy.
const RELEASE: Duration = Duration::from_secs(2);
const RELEASE_LOOK: Duration = Duration::from_millis(10);
/// For `gio`: a phone may first ask on its own screen.
const PROGRAM: Limits = Limits { time: Duration::from_secs(120), bytes: 1 << 20 };
/// "It failed, and the user has been told": GIO's `G_IO_ERROR_FAILED_HANDLED`.
const TOLD: &str = ".Code30";

/// Names a device for as long as it is there. Never used again for another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DeviceId(u64);

impl DeviceId {
    /// The device with this number.
    #[must_use]
    pub const fn new(number: u64) -> Self {
        Self(number)
    }
}

/// Something to open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: DeviceId,
    pub name: String,
    /// Its folder, if it is mounted.
    pub root: Option<PathBuf>,
    pub can_open: bool,
    pub can_unmount: bool,
    pub removal: Option<Removal>,
}

/// What is asked while a device is opened or let go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Question {
    Password {
        text: String,
        /// Where a name and a domain are wanted too, the ones to begin with.
        user: Option<String>,
        domain: Option<String>,
        can_be_kept: bool,
    },
    Choice {
        text: String,
        choices: Vec<String>,
    },
}

/// The answer to a [`Question`].
#[derive(Clone, PartialEq, Eq)]
pub enum Reply {
    Password {
        user: String,
        domain: String,
        password: String,
        is_kept: bool,
    },
    /// Counted from 0.
    Choice(usize),
    Cancel,
}

/// Without the password.
impl std::fmt::Debug for Reply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Password { user, .. } => write!(f, "Password of {user:?}"),
            Self::Choice(at) => write!(f, "Choice({at})"),
            Self::Cancel => write!(f, "Cancel"),
        }
    }
}

/// How something that was asked for ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    /// Opened: its folder.
    Opened(PathBuf),
    /// It may be unplugged.
    Gone,
    /// The user knows: they cancelled, or were told.
    Told,
    Failed(Error),
}

/// News of devices, told on other threads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceNews {
    /// Everything that is there, after a change.
    List(Vec<Device>),
    /// This folder's device is about to be let go, by us or by another program: whatever is shown of
    /// it is to be left now.
    Leaving(PathBuf),
    Ask(DeviceId, Question),
    /// Nobody wants an answer any more.
    Unask(DeviceId),
    Ended(DeviceId, End),
}

type Tell = Arc<dyn Fn(DeviceNews) + Send + Sync>;

/// The devices that were listed, with what the service calls them.
#[derive(Debug, Default)]
struct Known {
    last: u64,
    all: Vec<(DeviceId, Volume)>,
}

impl Known {
    /// Takes a new list. What was there keeps its number.
    fn update(&mut self, new: Vec<Volume>) {
        let mut old = std::mem::take(&mut self.all);
        for volume in new {
            let is_same = |(_, known): &(DeviceId, Volume)| {
                let same = |a: &str, b: &str| !a.is_empty() && a == b;
                let (a, b) = (&known.handles, &volume.handles);
                a.service == b.service
                    && (same(&a.volume, &b.volume)
                        || a.volume == b.volume && same(&a.mount, &b.mount)
                        || a.volume == b.volume
                            && a.mount == b.mount
                            && same(&a.address, &b.address))
            };
            let id = old.iter().position(is_same).map(|at| old.swap_remove(at).0);
            let id = id.unwrap_or_else(|| {
                self.last = self.last.saturating_add(1);
                DeviceId::new(self.last)
            });
            self.all.push((id, volume));
        }
    }

    fn devices(&self) -> Vec<Device> {
        let device = |(id, volume): &(DeviceId, Volume)| Device {
            id: *id,
            name: volume.name.clone(),
            root: volume.root.clone(),
            can_open: volume.root.is_some() || volume.can_mount,
            can_unmount: volume.can_unmount,
            removal: volume.removal,
        };
        self.all.iter().map(device).collect()
    }
}

enum Order {
    Heard(Message),
    /// The connection to the bus is gone.
    Deaf,
    Stop,
}

struct Shared {
    bus: Bus,
    tell: Tell,
    services: Vec<String>,
    /// Held while looking, so that an older list never replaces a newer one.
    looking: Mutex<()>,
    known: Mutex<Known>,
    /// The operations under way that may be asked for something. One per device.
    asked: Mutex<Vec<DeviceId>>,
}

/// The devices, watched until this is dropped.
pub struct Devices {
    shared: Arc<Shared>,
    orders: Sender<Order>,
}

impl std::fmt::Debug for Devices {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Devices").finish_non_exhaustive()
    }
}

/// The services that the desktop has: the one for drives, then those for phones and the like.
fn services(folders: &Folders) -> Vec<String> {
    let mut all = Vec::new();
    for folder in &folders.system_data {
        let Ok(files) = std::fs::read_dir(folder.join("gvfs/remote-volume-monitors")) else {
            continue;
        };
        for file in files.flatten() {
            let file = text(&file.path()).and_then(|text| KeyFile::parse(&text).ok());
            let name = file.and_then(|file| file.text("RemoteVolumeMonitor", "DBusName")?.ok());
            all.extend(name.filter(|name| name.starts_with("org.gtk.vfs.")));
        }
    }
    // The drives first, the others in an order that is always the same.
    all.sort_by_key(|name| (name != NATIVE, name.clone()));
    all.dedup();
    all
}

/// The error to show, or that the user knows.
fn end_of(refused: Refused) -> End {
    if refused.name.ends_with(TOLD) {
        return End::Told;
    }
    // GLib puts the error's name before its text.
    let text = match refused.text.strip_prefix("GDBus.Error:") {
        Some(rest) => rest.split_once(": ").map_or(rest, |(_, text)| text).to_owned(),
        None => refused.text,
    };
    End::Failed(Error::new(Kind::Failed, base::to_shown(text.as_bytes())))
}

/// `bytes` in base64, as the service wants a password.
fn base64(bytes: &[u8]) -> String {
    /// What six bits each are written as.
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for part in bytes.chunks(3) {
        let byte = |at: usize| u32::from(part.get(at).copied().unwrap_or_default());
        let all = byte(0) << 16 | byte(1) << 8 | byte(2);
        for (at, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            let letter = usize::try_from(all >> shift & 63).ok().and_then(|at| LETTERS.get(at));
            let is_there = at <= part.len();
            out.push(letter.filter(|_| is_there).map_or('=', |&letter| char::from(letter)));
        }
    }
    out
}

/// Does this process have anything open there? Only its own readers matter: others are the service's
/// to report.
fn is_held_by_us(root: &Path) -> bool {
    let Ok(open) = std::fs::read_dir("/proc/self/fd") else { return false };
    open.flatten().any(|file| std::fs::read_link(file.path()).is_ok_and(|to| to.starts_with(root)))
}

impl Shared {
    /// Lists everything anew, and tells it if it changed.
    fn look(&self) {
        let _alone = lock(&self.looking);
        let list = |service: &String| {
            let call =
                Call { destination: service, path: OBJECT, interface: INTERFACE, method: "List" };
            Some((service.clone(), self.bus.call(call, Vec::new(), Some(PATIENCE)).ok()?))
        };
        let lists: Vec<_> = self.services.iter().filter_map(list).collect();
        let call = Call {
            destination: TRACKER_SERVICE,
            path: TRACKER_OBJECT,
            interface: TRACKER,
            method: "ListMounts",
        };
        let foreign = self.bus.call(call, Vec::new(), Some(PATIENCE)).unwrap_or_default();
        let foreign = foreign.first().map_or(&[][..], Value::parts);
        let devices = {
            let mut known = lock(&self.known);
            let before = known.devices();
            known.update(volumes(&lists, foreign));
            Some(known.devices()).filter(|now| *now != before)
        };
        if let Some(devices) = devices {
            (self.tell)(DeviceNews::List(devices));
        }
    }

    /// What a signal asks of the user. Its second part is the number that we gave the operation.
    fn question(&self, message: &Message) -> Option<()> {
        let text = |at: usize| message.body.get(at).and_then(Value::as_text).map(str::to_owned);
        let number: u64 = text(1)?.strip_prefix("quoin")?.parse().ok()?;
        let id = DeviceId(number);
        if !lock(&self.asked).contains(&id) {
            return None;
        }
        // Shown as they come, but no part of them may hide another.
        let shown = |at: usize| Some(base::to_shown(text(at)?.as_bytes()));
        let choices = |at: usize| {
            let all = message.body.get(at).map_or(&[][..], Value::parts).iter();
            all.filter_map(|one| Some(base::to_shown(one.as_text()?.as_bytes()))).collect()
        };
        let question = match message.member.as_str() {
            "MountOpAskPassword" => {
                let flags = message.body.get(5)?.as_number()?;
                let wants = |flag: u64| flags & flag != 0;
                Question::Password {
                    text: shown(2)?,
                    user: text(3).filter(|_| wants(2)),
                    domain: text(4).filter(|_| wants(4)),
                    can_be_kept: wants(8),
                }
            }
            "MountOpAskQuestion" => Question::Choice { text: shown(2)?, choices: choices(3) },
            // Who keeps it busy: the names of those programs would need more than their numbers.
            "MountOpShowProcesses" => Question::Choice { text: shown(2)?, choices: choices(4) },
            "MountOpAborted" => {
                (self.tell)(DeviceNews::Unask(id));
                return None;
            }
            _ => return None,
        };
        (self.tell)(DeviceNews::Ask(id, question));
        Some(())
    }

    fn follow(&self, inbox: &Receiver<Order>) {
        self.look();
        let mut due: Option<Instant> = None;
        loop {
            let order = match due {
                None => inbox.recv().map_err(|_gone| RecvTimeoutError::Disconnected),
                Some(due) => inbox.recv_timeout(due.saturating_duration_since(Instant::now())),
            };
            match order {
                Ok(Order::Heard(message)) => {
                    if message.member == "MountPreUnmount" {
                        let root =
                            message.body.get(2).and_then(|mount| mount.parts().get(5)?.as_text());
                        if let Some(root) = root.and_then(logic::file_path) {
                            (self.tell)(DeviceNews::Leaving(root));
                        }
                    } else if message.member.starts_with("MountOp") {
                        let _nothing_more = self.question(&message);
                    } else if due.is_none() {
                        due = Instant::now().checked_add(BURST);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    due = None;
                    self.look();
                }
                Ok(Order::Deaf) => {
                    lock(&self.known).all.clear();
                    (self.tell)(DeviceNews::List(Vec::new()));
                }
                Ok(Order::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Calls a method of the device's service that may ask the user something.
    fn operate(&self, id: DeviceId, service: &str, method: &str, of: &str) -> Result<(), End> {
        let call = Call { destination: service, path: OBJECT, interface: INTERFACE, method };
        let body = vec![
            Value::text(of),
            Value::text(""),
            Value::U32(0),
            Value::text(&format!("quoin{}", id.0)),
        ];
        // Without a limit: a password may take its time.
        self.bus.call(call, body, None).map(drop).map_err(end_of)
    }

    fn open(&self, id: DeviceId, volume: &Volume) -> Result<PathBuf, End> {
        if let Some(root) = &volume.root {
            return Ok(root.clone());
        }
        let handles = &volume.handles;
        if handles.address.is_empty() {
            self.operate(id, &handles.service, "VolumeMount", &handles.volume)?;
        } else {
            gio(&["mount", &handles.address]).map_err(End::Failed)?;
        }
        // The list says where it is now.
        let end = Instant::now().checked_add(RELEASE);
        loop {
            let root = {
                self.look();
                let known = lock(&self.known);
                known
                    .all
                    .iter()
                    .find(|(known, _)| *known == id)
                    .and_then(|(_, now)| now.root.clone())
            };
            match root {
                Some(root) => return Ok(root),
                None if end.is_some_and(|end| Instant::now() < end) => thread::sleep(BURST),
                None => {
                    let text = "The device was mounted, but not as a local folder.";
                    return Err(End::Failed(Error::new(Kind::NotSupported, text)));
                }
            }
        }
    }

    fn let_go(
        &self,
        id: DeviceId,
        volume: &Volume,
        roots: &[PathBuf],
        how: Option<Removal>,
    ) -> Result<(), End> {
        for root in roots {
            (self.tell)(DeviceNews::Leaving(root.clone()));
        }
        // One that is stuck on a device that doesn't answer never lets go: then the system says so.
        let end = Instant::now().checked_add(RELEASE);
        while roots.iter().any(|root| is_held_by_us(root))
            && end.is_some_and(|end| Instant::now() < end)
        {
            thread::sleep(RELEASE_LOOK);
        }
        let handles = &volume.handles;
        match how {
            Some(Removal::Eject) => {
                self.operate(id, &handles.service, "DriveEject", &handles.drive)
            }
            Some(Removal::PowerOff) => {
                self.operate(id, &handles.service, "DriveStop", &handles.drive)
            }
            None if handles.mount.is_empty() => {
                let gone = gio(&["mount", "-u", &handles.address]);
                gone.map(drop).map_err(End::Failed)
            }
            None => self.operate(id, &handles.service, "MountUnmount", &handles.mount),
        }
    }
}

/// Runs `gio`, for what isn't a drive: its mounts belong to a process that `gio` finds.
fn gio(arguments: &[&str]) -> Result<Vec<u8>, Error> {
    let output =
        capture(Command::new("gio").args(arguments).env("LC_ALL", "C.UTF-8"), PROGRAM, None)?;
    if output.status.success() {
        return Ok(output.out);
    }
    let said = output.last_line();
    let text = said.rsplit_once(": ").map_or(said.as_str(), |(_, text)| text);
    Err(Error::new(Kind::Failed, if text.is_empty() { "It couldn't be done" } else { text }))
}

/// Something that is being done with a device. However its thread ends, that is told, and something
/// else can be done with the device.
struct Running {
    shared: Arc<Shared>,
    id: DeviceId,
    end: Option<End>,
}

impl Running {
    fn finish(mut self, end: Option<End>) {
        self.end = end;
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        lock(&self.shared.asked).retain(|asked| *asked != self.id);
        let failed = || End::Failed(Error::new(Kind::Failed, "It couldn't be done"));
        (self.shared.tell)(DeviceNews::Ended(self.id, self.end.take().unwrap_or_else(failed)));
    }
}

impl Devices {
    /// Starts watching. The first list may take a moment: the desktop's services are started for it.
    ///
    /// # Errors
    /// Without a session bus: there are no devices then.
    pub fn watch(
        address: &Path,
        folders: &Folders,
        tell: impl Fn(DeviceNews) + Send + Sync + 'static,
    ) -> Result<Self, Error> {
        let (orders, inbox) = channel();
        let heard = orders.clone();
        // Nobody listens only once this was dropped.
        let bus = Bus::connect(&Address::of(address), move |news| {
            let order = match news {
                News::Signal(message) => Order::Heard(message),
                News::Ended => Order::Deaf,
                // We have no objects and no name that others could want.
                News::Asked(_) | News::NameLost(_) => return,
            };
            drop(heard.send(order));
        })
        .map_err(|why| no_bus(&why))?;
        // Each by its name: any program can send us a signal that says it is about a drive.
        let hear = |service: &str, interface: &str| {
            let rule = Rule::new().sender(service).interface(interface);
            bus.follow(&rule).map(Following::for_good)
        };
        hear(TRACKER_SERVICE, TRACKER).map_err(refused)?;
        let mut services = services(folders);
        // One whose file says what can't be a name is none, and the others are there still.
        services.retain(|service| hear(service, INTERFACE).is_ok());
        // A service that comes, or goes and comes again.
        let rule = Rule::new().sender("org.freedesktop.DBus").member("NameOwnerChanged");
        bus.follow(&rule.first_below("org.gtk.vfs")).map_err(refused)?.for_good();
        let (known, asked) = (Mutex::default(), Mutex::default());
        let (tell, looking) = (Arc::new(tell), Mutex::default());
        let shared = Arc::new(Shared { bus, tell, services, looking, known, asked });
        let theirs = Arc::clone(&shared);
        let thread = thread::Builder::new().name("devices".to_owned());
        thread
            .spawn(move || theirs.follow(&inbox))
            .map_err(|why| Error::from_errno(why.raw_os_error().unwrap_or_default()))?;
        Ok(Self { shared, orders })
    }

    /// Does something with a device on a thread of its own, and tells how it ended, also when there
    /// can't be a thread. False, and nothing is told, if there is no such device now or something is
    /// being done with it.
    fn start(
        &self,
        id: DeviceId,
        what: impl FnOnce(&Shared, &Volume, &[Volume]) -> End + Send + 'static,
    ) -> bool {
        let all: Vec<Volume> = {
            let known = lock(&self.shared.known);
            let Some(at) = known.all.iter().position(|(known, _)| *known == id) else {
                return false;
            };
            // It comes first.
            let mut all: Vec<Volume> = known.all.iter().map(|(_, volume)| volume.clone()).collect();
            all.swap(0, at);
            all
        };
        {
            let mut asked = lock(&self.shared.asked);
            if asked.contains(&id) {
                return false;
            }
            asked.push(id);
        }
        let running = Running { shared: Arc::clone(&self.shared), id, end: None };
        let run = move || {
            let end = all.first().map(|volume| what(&running.shared, volume, &all));
            running.finish(end);
        };
        let started = thread::Builder::new().name("device".to_owned()).spawn(run);
        // Without a thread it ended at once, and that was told.
        drop(started);
        true
    }

    /// Opens a device: mounts it first if it isn't. False if there is no such device
    /// any more, or something is being done with it.
    #[must_use]
    pub fn open(&self, id: DeviceId) -> bool {
        self.start(id, move |shared, volume, _| match shared.open(id, volume) {
            Ok(root) => End::Opened(root),
            Err(end) => end,
        })
    }

    /// Unmounts a device. False as for [`Self::open`].
    #[must_use]
    pub fn unmount(&self, id: DeviceId) -> bool {
        self.start(id, move |shared, volume, all| {
            let roots = roots_gone_with(all, volume, false);
            shared.let_go(id, volume, &roots, None).err().unwrap_or(End::Gone)
        })
    }

    /// Ejects a device, or switches it off, with everything on the same drive. False as for
    /// [`Self::open`].
    #[must_use]
    pub fn remove(&self, id: DeviceId) -> bool {
        self.start(id, move |shared, volume, all| {
            let roots = roots_gone_with(all, volume, true);
            let Some(how) = volume.removal else { return End::Gone };
            shared.let_go(id, volume, &roots, Some(how)).err().unwrap_or(End::Gone)
        })
    }

    /// Answers a [`Question`]. Waits until the service has it, which is at once.
    ///
    /// # Errors
    /// If the service has gone meanwhile.
    pub fn reply(&self, id: DeviceId, reply: &Reply) -> Result<(), Error> {
        let service = {
            let known = lock(&self.shared.known);
            let found = known.all.iter().find(|(known, _)| *known == id);
            found.map(|(_, volume)| volume.handles.service.clone())
        };
        let service = service.ok_or_else(|| Error::new(Kind::NotFound, "The device has gone"))?;
        let empty = ("", "", "", false);
        let (result, (user, domain, password, is_kept), choice) = match reply {
            Reply::Password { user, domain, password, is_kept } => {
                (0, (user.as_str(), domain.as_str(), password.as_str(), *is_kept), 0)
            }
            Reply::Choice(at) => (0, empty, i32::try_from(*at).unwrap_or_default()),
            Reply::Cancel => (1, empty, 0),
        };
        let mut secret = password.as_bytes().to_vec();
        secret.push(0);
        let body = vec![
            Value::text(&format!("quoin{}", id.0)),
            Value::I32(result),
            Value::text(user),
            Value::text(domain),
            Value::text(&base64(&secret)),
            // In the user's keyring, or not at all.
            Value::I32(if is_kept { 2 } else { 0 }),
            Value::I32(choice),
            Value::Bool(false),
        ];
        let call = Call {
            destination: &service,
            path: OBJECT,
            interface: INTERFACE,
            method: "MountOpReply",
        };
        let answer = self.shared.bus.call(call, body, Some(PATIENCE));
        answer.map(drop).map_err(|refused| Error::new(Kind::Failed, refused.text))
    }
}

impl Drop for Devices {
    fn drop(&mut self) {
        // It has ended only if its thread has.
        drop(self.orders.send(Order::Stop));
    }
}

/// Where the session's bus is, if there is one.
#[must_use]
pub fn session_address(get: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let runtime = get("XDG_RUNTIME_DIR").map(PathBuf::from);
    let named = get("DBUS_SESSION_BUS_ADDRESS")
        .and_then(|address| Address::parse(&address, runtime.as_deref()));
    let named = named.and_then(|address| address.path().map(Path::to_owned));
    named.or_else(|| Some(runtime?.join("bus")))
}

#[cfg(test)]
mod tests {
    #[test]
    fn passwords_are_in_base64() {
        for (text, wanted) in
            [("", ""), ("a", "YQ=="), ("ab", "YWI="), ("abc", "YWJj"), ("\u{ff}~?", "w79+Pw==")]
        {
            assert_eq!(super::base64(text.as_bytes()), wanted);
        }
    }

    #[test]
    fn our_own_open_folders_are_seen() {
        let here = std::env::temp_dir();
        assert!(!super::is_held_by_us(&here.join("nothing")));
        let _open = std::fs::File::open(&here).unwrap();
        assert!(super::is_held_by_us(&here));
    }
}
