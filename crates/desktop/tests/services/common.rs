//! A bus, and services on it.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::fs::MetadataExt as _;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use dbus::{Address, Message, MessageKind, Sent, Value, Wishes};

/// So that tests in one process don't share a folder.
static MADE: AtomicU32 = AtomicU32::new(0);

/// A folder for one test, gone with it.
pub(crate) fn folder() -> PathBuf {
    let number = MADE.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("quoin-desktop-{}-{number}", std::process::id()));
    std::fs::create_dir_all(&root).expect("a folder");
    root
}

/// A real bus with nobody on it, and a folder. Both end with the test.
pub(crate) struct TestBus {
    daemon: Child,
    pub(crate) socket: PathBuf,
    pub(crate) root: PathBuf,
}

impl Drop for TestBus {
    fn drop(&mut self) {
        self.daemon.kill().unwrap_or_default();
        self.daemon.wait().map(drop).unwrap_or_default();
        std::fs::remove_dir_all(&self.root).unwrap_or_default();
    }
}

fn message(kind: MessageKind, interface: &str, member: &str, body: Vec<Value>) -> Message {
    Message {
        kind,
        serial: 7,
        path: "/a/path".to_owned(),
        interface: interface.to_owned(),
        member: member.to_owned(),
        destination: String::new(),
        sender: String::new(),
        body,
        wishes: Wishes::ALL,
    }
}

pub(crate) fn signal(interface: &str, member: &str, body: Vec<Value>) -> Message {
    message(MessageKind::Signal, interface, member, body)
}

/// To whoever asked.
pub(crate) fn reply(asked: &Message, kind: MessageKind, body: Vec<Value>) -> Message {
    Message { destination: asked.sender.clone(), ..message(kind, "", "", body) }
}

/// A service.
pub(crate) struct Peer(UnixStream);

fn written(message: &Message) -> Vec<u8> {
    message.encode().expect("a message").bytes
}

/// A call to the bus itself.
fn to_bus(member: &str, body: Vec<Value>) -> Message {
    Message {
        path: "/org/freedesktop/DBus".to_owned(),
        destination: "org.freedesktop.DBus".to_owned(),
        ..message(MessageKind::Call, "org.freedesktop.DBus", member, body)
    }
}

impl Peer {
    fn send(&self, message: &Message) {
        (&self.0).write_all(&written(message)).expect("written");
    }

    pub(crate) fn say(&self, interface: &str, member: &str, body: Vec<Value>) {
        self.send(&signal(interface, member, body));
    }

    /// Straight to everybody on the bus, whether they asked for it or not.
    pub(crate) fn press_on_all(&self, interface: &str, member: &str, body: &[Value]) {
        // The bus counts who comes, and no test has more. It says so if there is nobody.
        for number in 0..8 {
            let destination = format!(":1.{number}");
            self.send(&Message { destination, ..signal(interface, member, body.to_vec()) });
        }
    }

    /// Takes a name.
    pub(crate) fn take(&self, name: &str) {
        self.send(&to_bus("RequestName", vec![Value::text(name), Value::U32(0)]));
    }
}

/// Answers what comes until the bus ends.
fn serve(mut stream: UnixStream, mut answers: impl FnMut(&Message) -> Vec<Message>) {
    let mut input = Vec::new();
    loop {
        while let Sent::Whole(message, length) = Message::decode(&input) {
            input.drain(..length);
            let asked = message.filter(|message| message.kind == MessageKind::Call);
            for answer in asked.map(|asked| answers(&asked)).unwrap_or_default() {
                stream.write_all(&written(&answer)).expect("the bus is there");
            }
        }
        let mut chunk = [0; 4096];
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(length) => input.extend(chunk.get(..length).expect("read")),
        }
    }
}

impl TestBus {
    pub(crate) fn new() -> Self {
        let root = folder();
        let mut daemon = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("dbus-daemon runs");
        let mut address = String::new();
        let said = daemon.stdout.take().expect("its output");
        BufReader::new(said).read_line(&mut address).expect("its address");
        let socket = Address::parse(address.trim().as_ref(), None).expect("an address");
        let socket = socket.path().expect("a file").to_owned();
        Self { daemon, socket, root }
    }

    /// A service with these names, once it has them.
    pub(crate) fn serve(
        &self,
        names: &[&str],
        answers: impl FnMut(&Message) -> Vec<Message> + Send + 'static,
    ) -> Peer {
        let mut stream = UnixStream::connect(&self.socket).expect("connected");
        let uid = std::fs::metadata(&self.root).expect("made").uid().to_string();
        let hello = format!("\0AUTH EXTERNAL {}\r\n", base::to_hex(uid.as_ref()));
        stream.write_all(hello.as_bytes()).expect("written");
        let mut line = [0; 128];
        assert!(stream.read(&mut line).is_ok() && line.starts_with(b"OK "));
        stream.write_all(b"BEGIN\r\n").expect("written");
        let theirs = stream.try_clone().expect("two");
        let peer = Peer(stream);
        peer.send(&to_bus("Hello", Vec::new()));
        for name in names {
            peer.take(name);
        }
        std::thread::spawn(move || serve(theirs, answers));
        peer
    }
}
