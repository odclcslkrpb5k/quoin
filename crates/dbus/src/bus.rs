//! A connection to a bus.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::{Read as _, Write as _};
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use base::{Error, Kind, lock, to_hex};

use crate::message::{Message, MessageKind, Sent};
use crate::value::Value;

/// How long the bus itself has for an answer. It is a program on this machine.
const PATIENCE: Duration = Duration::from_secs(5);
/// The longest line in its greeting.
const LINE_MAX: usize = 4096;
/// What is read at once.
const CHUNK: usize = 16 << 10;
/// The bus itself.
const BUS: &str = "org.freedesktop.DBus";

/// The socket in a bus's address, such as "unix:path=/run/user/1000/bus". The first one, if there are
/// several; None if there is none of a kind that is known here.
#[must_use]
pub fn socket_path(address: &OsStr) -> Option<PathBuf> {
    address.as_bytes().split(|&byte| byte == b';').find_map(|one| {
        let mut parts = one.strip_prefix(b"unix:")?.split(|&byte| byte == b',');
        let path = parts.find_map(|part| part.strip_prefix(b"path="))?;
        Some(PathBuf::from(OsStr::from_bytes(path)))
    })
}

/// What is asked of whom.
#[derive(Clone, Copy, Debug)]
pub struct Call<'a> {
    pub destination: &'a str,
    pub path: &'a str,
    pub interface: &'a str,
    pub method: &'a str,
}

/// Why a call has no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    /// The error's name, such as "org.freedesktop.UDisks2.Error.DeviceBusy". Empty if none was sent:
    /// it took too long, or the connection ended.
    pub name: String,
    /// What it says, for the user.
    pub text: String,
}

/// Those who wait for an answer, by their call's number. None once the connection has ended.
type Waiting = Arc<Mutex<Option<HashMap<u32, Sender<Message>>>>>;

/// A connection. Dropping it ends it, and with it the thread that listens.
#[derive(Debug)]
pub struct Bus {
    stream: UnixStream,
    /// Held while a message is written, so that none is written into another.
    writing: Mutex<()>,
    waiting: Waiting,
    serial: AtomicU32,
}

fn failed(why: &std::io::Error) -> Error {
    let error = why
        .raw_os_error()
        .map_or_else(|| Error::new(Kind::Failed, why.to_string()), Error::from_errno);
    error.during("The message bus can't be reached")
}

/// Says who we are, which the bus asks the kernel to confirm.
fn greet(stream: &mut UnixStream) -> std::io::Result<()> {
    let uid = rustix::process::getuid().as_raw().to_string();
    let hex = to_hex(OsStr::new(&uid));
    stream.write_all(format!("\0AUTH EXTERNAL {hex}\r\n").as_bytes())?;
    let mut line = Vec::new();
    // Nothing else comes before we begin, so reading byte by byte takes no other message's.
    while !line.ends_with(b"\r\n") && line.len() < LINE_MAX {
        let mut byte = [0];
        stream.read_exact(&mut byte)?;
        line.extend(byte);
    }
    if !line.starts_with(b"OK ") {
        return Err(std::io::Error::other("it refused us"));
    }
    stream.write_all(b"BEGIN\r\n")
}

/// Reads until the connection ends.
fn listen(mut stream: UnixStream, waiting: &Waiting, on_signal: &mut dyn FnMut(Message)) {
    let mut input = Vec::new();
    let mut chunk = vec![0; CHUNK];
    loop {
        let mut used = 0_usize;
        loop {
            match Message::decode(input.get(used..).unwrap_or_default()) {
                Sent::Broken => return,
                Sent::Incomplete => break,
                Sent::Whole(message, length) => {
                    used = used.saturating_add(length);
                    let Some(message) = message else { continue };
                    match message.kind {
                        MessageKind::Signal => on_signal(message),
                        MessageKind::Answer(to) | MessageKind::Error(to, _) => {
                            let asker = lock(waiting).as_mut().and_then(|all| all.remove(&to));
                            // One that gave up waiting is gone.
                            asker.map(|asker| asker.send(message).ok());
                        }
                        // Nobody has a reason to call us.
                        MessageKind::Call => {}
                    }
                }
            }
        }
        input.drain(..used);
        match stream.read(&mut chunk) {
            Ok(0) => return,
            Ok(length) => input.extend(chunk.get(..length).unwrap_or_default()),
            Err(why) if why.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_gone) => return,
        }
    }
}

impl Bus {
    /// Connects to the bus at `address`. Signals that were asked for ([`Bus::follow`]) go to
    /// `on_signal`, on a thread of the connection's own; it is told of the end with None. It may not
    /// call: the answers come on the same thread.
    ///
    /// # Errors
    /// If there is no bus, or it won't have us.
    pub fn connect(
        address: &std::path::Path,
        mut on_signal: impl FnMut(Option<Message>) + Send + 'static,
    ) -> Result<Self, Error> {
        let mut stream = UnixStream::connect(address).map_err(|why| failed(&why))?;
        stream.set_read_timeout(Some(PATIENCE)).map_err(|why| failed(&why))?;
        stream.set_write_timeout(Some(PATIENCE)).map_err(|why| failed(&why))?;
        greet(&mut stream).map_err(|why| failed(&why))?;
        stream.set_read_timeout(None).map_err(|why| failed(&why))?;
        let waiting: Waiting = Arc::new(Mutex::new(Some(HashMap::new())));
        let (theirs, known) = (stream.try_clone().map_err(|why| failed(&why))?, waiting.clone());
        let listening = move || {
            listen(theirs, &known, &mut |message| on_signal(Some(message)));
            // Whoever waits hears that nothing will come.
            drop(lock(&known).take());
            on_signal(None);
        };
        let thread = thread::Builder::new().name("dbus".to_owned());
        thread.spawn(listening).map_err(|why| failed(&why))?;
        let bus = Self { stream, writing: Mutex::new(()), waiting, serial: AtomicU32::new(1) };
        bus.ask_bus("Hello", Vec::new())?;
        Ok(bus)
    }

    fn ask_bus(&self, method: &str, body: Vec<Value>) -> Result<Vec<Value>, Error> {
        let path = "/org/freedesktop/DBus";
        let call = Call { destination: BUS, path, interface: BUS, method };
        let answer = self.call(call, body, Some(PATIENCE));
        answer.map_err(|refused| Error::new(Kind::Failed, refused.text))
    }

    /// Asks for the signals that fit a rule, such as "type='signal',sender='org.freedesktop.UDisks2'".
    ///
    /// # Errors
    /// If the bus refuses.
    pub fn follow(&self, rule: &str) -> Result<(), Error> {
        self.ask_bus("AddMatch", vec![Value::text(rule)]).map(drop)
    }

    /// Calls a method and waits for its answer: for ever without a `limit`, as the user may be asked
    /// for a password first.
    ///
    /// # Errors
    /// What it was refused with.
    pub fn call(
        &self,
        call: Call<'_>,
        body: Vec<Value>,
        limit: Option<Duration>,
    ) -> Result<Vec<Value>, Refused> {
        let gone = |text: &str| Refused { name: String::new(), text: text.to_owned() };
        let ended = || gone("The message bus has gone away");
        let serial = self.serial.fetch_add(1, Ordering::Relaxed);
        let message = Message {
            kind: MessageKind::Call,
            serial,
            path: call.path.to_owned(),
            interface: call.interface.to_owned(),
            member: call.method.to_owned(),
            destination: call.destination.to_owned(),
            sender: String::new(),
            body,
        };
        let (tell, answer) = channel();
        lock(&self.waiting).as_mut().ok_or_else(ended)?.insert(serial, tell);
        let written = {
            let _alone = lock(&self.writing);
            (&self.stream).write_all(&message.encode())
        };
        if written.is_err() {
            // Half a message may be out: nothing after it would make sense.
            self.end();
            return Err(ended());
        }
        let answer = wait(&answer, limit).map_err(|why| match why {
            RecvTimeoutError::Disconnected => ended(),
            RecvTimeoutError::Timeout => {
                lock(&self.waiting).as_mut().map(|all| all.remove(&serial));
                gone("It took too long to answer")
            }
        })?;
        match answer.kind {
            MessageKind::Error(_, name) => {
                let text = answer.body.first().and_then(Value::as_text).unwrap_or(&name).to_owned();
                Err(Refused { name, text })
            }
            MessageKind::Answer(_) | MessageKind::Call | MessageKind::Signal => Ok(answer.body),
        }
    }

    fn end(&self) {
        // If it has ended already, so much the better.
        self.stream.shutdown(std::net::Shutdown::Both).unwrap_or_default();
    }
}

fn wait(answer: &Receiver<Message>, limit: Option<Duration>) -> Result<Message, RecvTimeoutError> {
    match limit {
        Some(limit) => answer.recv_timeout(limit),
        None => answer.recv().map_err(|_gone| RecvTimeoutError::Disconnected),
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        self.end();
    }
}
