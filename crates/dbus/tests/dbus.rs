//! D-Bus against the real thing: a bus of the test's own, and `gdbus` at its other end.
#![expect(clippy::expect_used, reason = "a failure here is a failed test")]

use std::io::{BufRead as _, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::channel;
use std::time::Duration;

use dbus::{Bus, Call, Message, MessageKind, Sent, Type, Value};

const PATIENCE: Duration = Duration::from_secs(10);

/// A bus, ended with the test.
struct Daemon {
    child: Child,
    address: String,
}

impl Daemon {
    fn new() -> Self {
        let mut child = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("dbus-daemon runs");
        let mut address = String::new();
        let out = child.stdout.take().expect("its output");
        BufReader::new(out).read_line(&mut address).expect("its address");
        Self { child, address: address.trim().to_owned() }
    }

    fn path(&self) -> PathBuf {
        dbus::socket_path(self.address.as_ref()).expect("a socket")
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.child.kill().unwrap_or_default();
        self.child.wait().map(drop).unwrap_or_default();
    }
}

fn ask(method: &str) -> Call<'_> {
    let (destination, path) = ("org.freedesktop.DBus", "/org/freedesktop/DBus");
    Call { destination, path, interface: destination, method }
}

fn odd_values() -> Vec<Value> {
    let entry = |key: &str, value: Value| Value::Entry(Box::new(Value::text(key)), Box::new(value));
    let numbers = Type::Entry(Box::new(Type::Text), Box::new(Type::U64));
    vec![
        Value::Byte(7),
        Value::Struct(vec![Value::U64(u64::MAX), Value::Bool(true), Value::I16(-2)]),
        Value::Array(numbers.into(), vec![entry("ä", Value::U64(1)), entry("", Value::U64(2))]),
        Value::Array(Type::U64.into(), Vec::new()),
        Value::Bytes(b"/media/x\0".to_vec()),
        Value::options([("a", Value::text("b")), ("c", Value::Double(0.5))]),
        Value::Struct(vec![Value::I32(-1).variant().variant()]),
    ]
}

#[test]
fn a_message_is_read_as_it_was_written() {
    let message = Message {
        kind: MessageKind::Error(9, "x.y".to_owned()),
        serial: 3,
        path: "/a/b".to_owned(),
        interface: "i.f".to_owned(),
        member: "M".to_owned(),
        destination: ":1.2".to_owned(),
        sender: String::new(),
        body: odd_values(),
    };
    let bytes = message.encode();
    for length in 0..bytes.len() {
        assert_eq!(Message::decode(bytes.get(..length).expect("shorter")), Sent::Incomplete);
    }
    let length = bytes.len();
    assert_eq!(Message::decode(&[bytes, vec![9; 40]].concat()), Sent::Whole(Some(message), length));
    assert_eq!(Message::decode(&[b'x'; 16]), Sent::Broken);
    let mut huge = vec![b'l', 1, 0, 1];
    huge.extend([255; 12]);
    assert_eq!(Message::decode(&huge), Sent::Broken);
}

/// Found by fuzzing: a path that was sent as a text was taken as one, though it is none.
#[test]
fn what_a_message_says_of_itself_has_the_right_type() {
    let message = Message {
        kind: MessageKind::Signal,
        serial: 7,
        path: "/a".to_owned(),
        interface: "b.c".to_owned(),
        member: "d".to_owned(),
        destination: String::new(),
        sender: ":1.2".to_owned(),
        body: vec![Value::text("no")],
    };
    let bytes = message.encode();
    assert_eq!(Message::decode(&bytes), Sent::Whole(Some(message), bytes.len()));
    // Each field is its number, and then a variant: the length of its type's name, and that.
    for (code, was, not) in
        [(1, b'o', b's'), (2, b's', b'o'), (3, b's', b'g'), (7, b's', b'o'), (8, b'g', b's')]
    {
        let at = bytes.windows(4).position(|four| four == [code, 1, was, 0]).expect("the field");
        let mut wrong = bytes.clone();
        wrong[at.saturating_add(2)] = not;
        assert_eq!(Message::decode(&wrong), Sent::Broken, "field {code}");
    }
}

#[test]
fn signatures_are_types() {
    for good in ["", "y", "a{sv}", "a{oa{sa{sv}}}", "(i(ss))aay"] {
        assert!(Type::parse_all(good).is_some(), "{good}");
    }
    let deep = "a".repeat(100) + "y";
    for bad in ["a", "()", "(", ")", "{sv}", "a{vs}", "a{s}", "a{sss}", "z", &deep] {
        assert!(Type::parse_all(bad).is_none(), "{bad}");
    }
}

#[test]
fn it_talks_with_a_real_bus() {
    let daemon = Daemon::new();
    let (tell, news) = channel();
    let bus = Bus::connect(&daemon.path(), move |message| tell.send(message).unwrap_or_default());
    let bus = bus.expect("connected");
    let names = bus.call(ask("ListNames"), Vec::new(), Some(PATIENCE)).expect("an answer");
    let names = names.first().expect("a list").parts();
    assert!(names.iter().any(|name| name.as_text() == Some("org.freedesktop.DBus")), "{names:?}");
    let refused =
        bus.call(ask("Nonsense"), Vec::new(), Some(PATIENCE)).expect_err("no such method");
    assert_eq!(refused.name, "org.freedesktop.DBus.Error.UnknownMethod");

    // What another program sends, all kinds of values included.
    bus.follow("type='signal',interface='x.Quoin'").expect("followed");
    let sent = Command::new("gdbus")
        .env("DBUS_SESSION_BUS_ADDRESS", &daemon.address)
        .args(["emit", "--session", "--object-path", "/x"])
        .args(["--signal", "x.Quoin.Odd", "(byte 7, uint64 5)", "{'k': <[byte 1, 2]>}", "[@at []]"])
        .status();
    assert!(sent.expect("gdbus runs").success());
    let heard = loop {
        let message = news.recv_timeout(PATIENCE).expect("the signal").expect("no end");
        if message.interface == "x.Quoin" {
            break message;
        }
    };
    assert_eq!(heard.member, "Odd");
    let [pair, map, arrays] = heard.body.as_slice() else { panic!("{heard:?}") };
    assert_eq!(pair.parts(), [Value::Byte(7), Value::U64(5)]);
    assert_eq!(map.get("k").and_then(Value::as_bytes), Some(&[1, 2][..]));
    assert_eq!(arrays.parts(), [Value::Array(Type::U64.into(), Vec::new())]);
}

#[test]
fn the_end_of_the_bus_is_heard() {
    let daemon = Daemon::new();
    let (tell, news) = channel();
    let bus = Bus::connect(&daemon.path(), move |message| tell.send(message).unwrap_or_default());
    let bus = bus.expect("connected");
    drop(daemon);
    while news.recv_timeout(PATIENCE).expect("the end").is_some() {}
    let refused = bus.call(ask("ListNames"), Vec::new(), None).expect_err("nobody there");
    assert_eq!(refused.name, "");
    assert!(Bus::connect(std::path::Path::new("/not/there"), |_| ()).is_err());
}
