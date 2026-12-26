//! Devices, with a volume service of the test's own.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use base::lock;
use dbus::{Message, MessageKind, Type, Value};
use desktop::{Device, DeviceNews, Devices, End, Folders, Question, Removal, Reply};

use crate::common::{Peer, TestBus, reply, signal};

const PATIENCE: Duration = Duration::from_secs(10);
const SERVICE: &str = "org.gtk.vfs.UDisks2VolumeMonitor";
const INTERFACE: &str = "org.gtk.Private.RemoteVolumeMonitor";

/// What the service has: one stick with an encrypted volume and a plain one, and what it was asked.
#[derive(Default)]
struct State {
    /// Where the plain one is, if it is mounted.
    plain: Option<PathBuf>,
    /// The same for the encrypted one.
    secret: Option<PathBuf>,
    /// A mounted phone's folder.
    phone: Option<PathBuf>,
    is_gone: bool,
    /// Unmounting fails.
    is_busy: bool,
    asked: Vec<String>,
    /// Whether the service saw a folder of ours open there.
    was_held: bool,
    /// The call that waits for a password.
    waiting: Option<Message>,
}

fn text(text: &str) -> Value {
    Value::text(text)
}

fn texts(all: &[&str]) -> Value {
    Value::Array(Type::Text.into(), all.iter().map(|one| text(one)).collect())
}

fn pairs() -> Value {
    Value::Array(Type::Entry(Box::new(Type::Text), Box::new(Type::Text)).into(), Vec::new())
}

fn volume(id: &str, name: &str, root: Option<&PathBuf>, more: Value) -> Value {
    let mount = if root.is_some() { format!("m-{id}") } else { String::new() };
    let mut parts = vec![text(id), text(name), text(""), text(""), text(""), text("")];
    parts.extend([Value::Bool(true), Value::Bool(false), text("d1"), text(&mount), pairs()]);
    parts.extend([text(id), more]);
    Value::Struct(parts)
}

fn mount(id: &str, name: &str, root: &Path) -> Value {
    let uri = format!("file://{}", root.to_str().expect("text"));
    let mut parts = vec![text(&format!("m-{id}")), text(name), text(""), text(""), text("")];
    parts.extend([text(&uri), Value::Bool(true), text(id), texts(&[]), text(id)]);
    parts.push(Value::options([]));
    Value::Struct(parts)
}

fn array(like: &str, all: Vec<Value>) -> Value {
    let of = Type::parse_all(like).and_then(|all| all.into_iter().next()).expect("a type");
    Value::Array(of.into(), all)
}

impl State {
    fn lists(&self) -> Vec<Value> {
        let (mut drives, mut volumes, mut mounts) = (Vec::new(), Vec::new(), Vec::new());
        if !self.is_gone {
            let mut drive = vec![text("d1"), text("A Stick"), text(""), text("")];
            drive.extend([true, false, true, true, true, false, false, false].map(Value::Bool));
            drive.extend([Value::U32(1), texts(&["v2", "v1"]), pairs(), text("1")]);
            drive.push(Value::options([]));
            drives.push(Value::Struct(drive));
            volumes.push(volume("v2", "Secret", self.secret.as_ref(), Value::options([])));
            volumes.push(volume("v1", "MY_USB", self.plain.as_ref(), Value::options([])));
            mounts.extend(self.plain.iter().map(|root| mount("v1", "MY_USB", root)));
            mounts.extend(self.secret.iter().map(|root| mount("v2", "Secret", root)));
        }
        vec![
            array("(ssssbbbbbbbbuasa{ss}sa{sv})", drives),
            array("(ssssssbbssa{ss}sa{sv})", volumes),
            array("(ssssssbsassa{sv})", mounts),
        ]
    }

    fn foreign(&self) -> Vec<Value> {
        let phone = self.phone.iter().map(|root| {
            let mut folder = root.to_str().expect("text").as_bytes().to_vec();
            folder.push(0);
            let mut parts = vec![text(":1.1"), Value::Path("/m/1".to_owned()), text("Phone")];
            parts.extend((0..5).map(|_| text("")));
            let of = |bytes: &[u8]| Value::Bytes(bytes.to_vec());
            let about = Value::options([("type", of(b"mtp\0")), ("host", of(b"Ph one\0"))]);
            parts.extend([Value::Bool(true), Value::Bytes(folder)]);
            parts.extend([Value::Struct(vec![of(b"/\0"), about]), of(b"")]);
            Value::Struct(parts)
        });
        vec![array("(sossssssbay(aya{sv})ay)", phone.collect())]
    }
}

/// The bus and the service, ended with the test.
struct Service {
    bus: TestBus,
    peer: Peer,
    state: Arc<Mutex<State>>,
}

fn is_open(root: &Path) -> bool {
    let files = std::fs::read_dir("/proc/self/fd").expect("our files").flatten();
    files
        .into_iter()
        .any(|file| std::fs::read_link(file.path()).is_ok_and(|to| to.starts_with(root)))
}

fn answers(asked: &Message, state: &mut State, root: &Path) -> Vec<Message> {
    let done = |body: Vec<Value>| vec![reply(asked, MessageKind::Answer(asked.serial), body)];
    let word =
        |at: usize| asked.body.get(at).and_then(Value::as_text).unwrap_or_default().to_owned();
    let folder = root.join("mnt");
    match asked.member.as_str() {
        "List" => return done(state.lists()),
        "ListMounts" => return done(state.foreign()),
        _ => state.asked.push(format!("{} {}", asked.member, word(0))),
    }
    match asked.member.as_str() {
        "VolumeMount" if word(0) == "v2" => {
            state.waiting = Some(asked.clone());
            let mut body = vec![text(SERVICE), text(&word(3)), text("Unlock\nSecret?")];
            body.extend([text("me"), text(""), Value::U32(1 | 8)]);
            return vec![signal(INTERFACE, "MountOpAskPassword", body)];
        }
        "MountOpReply" => {
            let first = state.waiting.take().expect("somebody waits");
            let is_right = word(4) == "b3BlbgA=" && asked.body.get(1) == Some(&Value::I32(0));
            let mut all = done(Vec::new());
            all.push(if is_right {
                state.secret = Some(folder.join("secret"));
                reply(&first, MessageKind::Answer(first.serial), Vec::new())
            } else {
                let name = "org.gtk.GDBus.UnmappedGError.Quark._g_2dio_2derror_2dquark.Code30";
                reply(&first, MessageKind::Error(first.serial, name.to_owned()), vec![text("no")])
            });
            return all;
        }
        "VolumeMount" => state.plain = Some(folder.join("plain")),
        "MountUnmount" | "DriveEject" => {
            state.was_held = is_open(&folder);
            if state.is_busy {
                let name = "org.gtk.GDBus.UnmappedGError.Quark._g_2dio_2derror_2dquark.Code26";
                let why = vec![text(
                    "GDBus.Error:org.freedesktop.UDisks2.Error.DeviceBusy: target is busy",
                )];
                return vec![reply(asked, MessageKind::Error(asked.serial, name.to_owned()), why)];
            }
            state.plain = None;
            state.is_gone = asked.member == "DriveEject";
        }
        _ => {}
    }
    done(Vec::new())
}

impl Service {
    fn new() -> Self {
        let bus = TestBus::new();
        for folder in ["mnt/plain", "mnt/secret", "gvfs/remote-volume-monitors"] {
            std::fs::create_dir_all(bus.root.join(folder)).expect("a folder");
        }
        let about = format!("[RemoteVolumeMonitor]\nDBusName={SERVICE}\n");
        let file = bus.root.join("gvfs/remote-volume-monitors/u.monitor");
        std::fs::write(file, about).expect("written");
        let state = Arc::new(Mutex::new(State::default()));
        let (known, root) = (Arc::clone(&state), bus.root.clone());
        let peer = bus.serve(&[SERVICE, "org.gtk.vfs.Daemon"], move |asked| {
            answers(asked, &mut lock(&known), &root)
        });
        Self { bus, peer, state }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    fn say(&self, member: &str, body: Vec<Value>) {
        self.peer.say(INTERFACE, member, body);
    }

    fn at(&self, name: &str) -> PathBuf {
        self.bus.root.join("mnt").join(name)
    }

    fn watch(&self) -> Watching {
        let get = |name: &str| match name {
            "HOME" | "XDG_DATA_DIRS" => Some(self.bus.root.clone().into_os_string()),
            _ => None,
        };
        let folders = Folders::from_environment(&get).expect("a home");
        let (tell, news) = channel();
        let tell = Mutex::new(tell);
        let tell = move |news| lock(&tell).send(news).unwrap_or_default();
        let devices = Devices::watch(&self.bus.socket, &folders, tell).expect("a bus");
        Watching { devices, news }
    }
}

struct Watching {
    devices: Devices,
    news: Receiver<DeviceNews>,
}

impl Watching {
    fn next(&self) -> DeviceNews {
        self.news.recv_timeout(PATIENCE).expect("news")
    }

    /// Waits for a list that is as wanted.
    fn list(&self, is_wanted: impl Fn(&[Device]) -> bool) -> Vec<Device> {
        let end = Instant::now().checked_add(PATIENCE).expect("soon");
        while Instant::now() < end {
            if let DeviceNews::List(devices) = self.next()
                && is_wanted(&devices)
            {
                return devices;
            }
        }
        panic!("no such list came");
    }

    /// How the operation under way ends, and the folders that were to be left before.
    fn end(&self) -> (End, Vec<PathBuf>) {
        let mut left = Vec::new();
        loop {
            match self.next() {
                DeviceNews::Ended(_, end) => return (end, left),
                DeviceNews::Leaving(root) => left.push(root),
                DeviceNews::List(_) | DeviceNews::Ask(..) | DeviceNews::Unask(_) => {}
            }
        }
    }
}

fn named<'a>(devices: &'a [Device], name: &str) -> &'a Device {
    devices.iter().find(|device| device.name == name).expect("it is there")
}

#[test]
fn a_stick_is_opened_and_ejected() {
    let service = Service::new();
    let watching = service.watch();
    let devices = watching.list(|devices| !devices.is_empty());
    let names: Vec<&str> = devices.iter().map(|device| device.name.as_str()).collect();
    assert_eq!(names, ["MY_USB", "Secret"], "in the service's order");
    let stick = named(&devices, "MY_USB");
    assert!(stick.can_open && !stick.can_unmount && stick.root.is_none());
    assert_eq!(stick.removal, Some(Removal::Eject));

    assert!(watching.devices.open(stick.id));
    assert_eq!(watching.end().0, End::Opened(service.at("plain")));
    // What somebody else does is seen too, and it is the same device still.
    service.state().secret = Some(service.at("secret"));
    service.say("MountAdded", vec![text(SERVICE)]);
    let now = watching.list(|devices| named(devices, "Secret").root.is_some());
    assert_eq!(named(&now, "MY_USB").id, stick.id);
    assert!(named(&now, "MY_USB").can_unmount);

    // We read a folder there, and leave it once we are told: only then is it ejected, with all of it.
    let reading = std::fs::File::open(service.at("plain")).expect("a folder");
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        drop(reading);
    });
    assert!(watching.devices.remove(stick.id));
    assert!(!watching.devices.remove(stick.id), "one thing at a time");
    let (end, left) = watching.end();
    assert_eq!((end, left), (End::Gone, vec![service.at("plain"), service.at("secret")]));
    assert!(!service.state().was_held);
    assert_eq!(service.state().asked, ["VolumeMount v1", "DriveEject d1"]);
    service.say("DriveDisconnected", vec![text(SERVICE)]);
    watching.list(<[Device]>::is_empty);
    assert!(!watching.devices.open(stick.id), "it has gone");
}

#[test]
fn a_password_is_asked_for() {
    let service = Service::new();
    let watching = service.watch();
    let devices = watching.list(|devices| !devices.is_empty());
    let id = named(&devices, "Secret").id;
    let ask = || loop {
        if let DeviceNews::Ask(asked, question) = watching.next() {
            assert_eq!(asked, id);
            return question;
        }
    };
    let password = |password: &str| Reply::Password {
        user: String::new(),
        domain: String::new(),
        password: password.to_owned(),
        is_kept: false,
    };
    assert!(!format!("{:?}", password("open")).contains("open"));
    assert!(watching.devices.open(id));
    let Question::Password { text, user, domain, can_be_kept } = ask() else {
        panic!("another question")
    };
    assert_eq!((user, domain, can_be_kept), (None, None, true));
    assert!(text.starts_with("Unlock"), "{text}");
    // It is wrong, or the user gives up: they know.
    watching.devices.reply(id, &Reply::Cancel).expect("sent");
    assert_eq!(watching.end().0, End::Told);
    assert!(watching.devices.open(id));
    ask();
    watching.devices.reply(id, &password("open")).expect("sent");
    assert_eq!(watching.end().0, End::Opened(service.at("secret")));
}

#[test]
fn a_stranger_is_not_heard() {
    let service = Service::new();
    let watching = service.watch();
    let devices = watching.list(|devices| !devices.is_empty());
    let id = named(&devices, "Secret").id;
    assert!(watching.devices.open(id));
    while !matches!(watching.next(), DeviceNews::Ask(..)) {}
    let stranger = service.bus.serve(&[], |_| Vec::new());
    // It guessed the number of what is under way.
    let number = service.state().waiting.as_ref().and_then(|call| call.body.get(3).cloned());
    let mut body = vec![text(SERVICE), number.expect("it is asked"), text("Your bank's, please")];
    body.extend([text(""), text(""), Value::U32(1)]);
    stranger.press_on_all(INTERFACE, "MountOpAskPassword", &body);
    let body = [text(SERVICE), text("m-v1"), mount("v1", "MY_USB", &service.at("plain"))];
    stranger.press_on_all(INTERFACE, "MountPreUnmount", &body);
    stranger.press_on_all("org.gtk.vfs.MountTracker", "MountPreUnmount", &body);
    // Its name is news, which comes after what it said: everything is looked at again.
    service.state().phone = Some(service.at("plain"));
    stranger.take("org.gtk.vfs.Stranger");
    let DeviceNews::List(devices) = watching.next() else { panic!("a stranger was heard") };
    named(&devices, "Phone");
    watching.devices.reply(id, &Reply::Cancel).expect("sent");
    assert_eq!(watching.end().0, End::Told);
}

#[test]
fn what_keeps_a_device_is_said() {
    let service = Service::new();
    service.state().plain = Some(service.at("plain"));
    let watching = service.watch();
    let devices = watching.list(|devices| !devices.is_empty());
    service.state().is_busy = true;
    assert!(watching.devices.unmount(named(&devices, "MY_USB").id));
    let (End::Failed(error), left) = watching.end() else { panic!("it can't have gone") };
    assert_eq!((error.text.as_str(), left), ("target is busy", vec![service.at("plain")]));
    // Another program unmounts it: its folders are left first.
    let body = vec![text(SERVICE), text("m-v1"), mount("v1", "MY_USB", &service.at("plain"))];
    service.say("MountPreUnmount", body);
    assert_eq!(watching.next(), DeviceNews::Leaving(service.at("plain")));
}

#[test]
fn phones_are_there_once_mounted() {
    let service = Service::new();
    service.state().phone = Some(service.at("plain"));
    let watching = service.watch();
    let devices = watching.list(|devices| devices.len() == 3);
    let phone = named(&devices, "Phone");
    assert_eq!(phone.root, Some(service.at("plain")));
    assert!(phone.can_unmount && phone.removal.is_none());
    assert!(watching.devices.open(phone.id));
    assert_eq!(watching.end().0, End::Opened(service.at("plain")));
}

#[test]
fn without_services_there_is_nothing() {
    let service = Service::new();
    let watching = service.watch();
    watching.list(|devices| !devices.is_empty());
    drop(service);
    watching.list(<[Device]>::is_empty);
    assert!(
        Devices::watch(
            Path::new("/not/there"),
            &Folders::from_environment(&|_| Some("/".into())).expect("a home"),
            |_| ()
        )
        .is_err()
    );
}
