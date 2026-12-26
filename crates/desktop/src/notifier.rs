//! Notifications: small messages of the desktop, for what happens when no window shows it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Duration;

use base::Error;
use dbus::{Address, Bus, Call, Type, Value};

/// What shows a notification, on any desktop.
const CALL: Call<'_> = Call {
    destination: "org.freedesktop.Notifications",
    path: "/org/freedesktop/Notifications",
    interface: "org.freedesktop.Notifications",
    method: "Notify",
};
/// The icon that Quoin installs.
const ICON: &str = "io.github.odclcslkrpb5k.Quoin";
const PATIENCE: Duration = Duration::from_secs(5);
/// How long one that goes away by itself stays, in milliseconds.
const PASSING_MS: i32 = 5000;

/// One message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// What it is about: a newer one about the same replaces it.
    pub key: String,
    pub title: String,
    pub text: String,
    /// It goes away by itself after a few seconds. Others stay until they are dismissed.
    pub is_passing: bool,
}

/// Shows them. The bus is asked for with the first one, on a thread that never holds anybody up.
#[derive(Debug)]
pub struct Notifier(Sender<Note>);

/// `text` as the markup that a notification's text is.
fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn show(bus: &Bus, note: &Note, replaces: u32) -> Option<u32> {
    let urgency = Value::Byte(u8::from(!note.is_passing));
    let hints = Value::options([("urgency", urgency), ("desktop-entry", Value::text("quoin"))]);
    let body = vec![
        Value::text("Quoin"),
        Value::U32(replaces),
        Value::text(ICON),
        Value::text(&note.title),
        Value::text(&escaped(&note.text)),
        Value::Array(Type::Text.into(), Vec::new()),
        hints,
        // 0: until it is dismissed.
        Value::I32(if note.is_passing { PASSING_MS } else { 0 }),
    ];
    // Without anything that shows them, they are lost, as they always were.
    let answer = bus.call(CALL, body, Some(PATIENCE)).ok()?;
    u32::try_from(answer.first()?.as_number()?).ok()
}

fn run(address: &std::path::Path, notes: &Receiver<Note>) {
    let mut bus = None;
    let mut shown = HashMap::new();
    for note in notes {
        if bus.is_none() {
            bus = Bus::connect(&Address::of(address), |_| ()).ok();
        }
        let Some(connected) = &bus else { continue };
        let replaces = shown.get(&note.key).copied().unwrap_or_default();
        if let Some(id) = show(connected, &note, replaces) {
            shown.insert(note.key, id);
        } else {
            // Perhaps the bus is a new one the next time.
            bus = None;
            shown.clear();
        }
    }
}

impl Notifier {
    /// `address`: the session's bus.
    ///
    /// # Errors
    /// When there are too many threads.
    pub fn new(address: PathBuf) -> Result<Self, Error> {
        let (sender, notes) = channel();
        let thread = thread::Builder::new().name("notifications".to_owned());
        let started = thread.spawn(move || run(&address, &notes));
        started.map_err(|why| Error::from_errno(why.raw_os_error().unwrap_or_default()))?;
        Ok(Self(sender))
    }

    /// Shows one, some time soon.
    pub fn show(&self, note: Note) {
        // Its thread ends only with this.
        drop(self.0.send(note));
    }
}
