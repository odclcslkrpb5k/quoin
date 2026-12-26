//! Notifications, and what the system says of sleep and networks.

use std::sync::mpsc::channel;
use std::time::Duration;

use dbus::{MessageKind, Value};
use desktop::{Note, Notifier, SystemNews, SystemWatch};

use crate::common::{TestBus, reply};

const PATIENCE: Duration = Duration::from_secs(10);

#[test]
fn a_newer_notification_replaces_the_one_before() {
    let bus = TestBus::new();
    let (tell, notes) = channel();
    let mut last = 40;
    let _service = bus.serve(&["org.freedesktop.Notifications"], move |asked| {
        last += 1;
        tell.send(asked.body.clone()).expect("the test waits");
        vec![reply(asked, MessageKind::Answer(asked.serial), vec![Value::U32(last)])]
    });
    let notifier = Notifier::new(bus.socket.clone()).expect("a thread");
    let note = |key: &str, is_passing| Note {
        key: key.to_owned(),
        title: "Saved <a>".to_owned(),
        text: "a & <b>".to_owned(),
        is_passing,
    };
    let shown = |key, is_passing| {
        notifier.show(note(key, is_passing));
        notes.recv_timeout(PATIENCE).expect("it is shown")
    };
    let first = shown("one", false);
    assert_eq!(first.first(), Some(&Value::text("Quoin")));
    assert_eq!(first.get(1), Some(&Value::U32(0)), "nothing to replace");
    // Only the text is markup.
    assert_eq!(first.get(3), Some(&Value::text("Saved <a>")));
    assert_eq!(first.get(4), Some(&Value::text("a &amp; &lt;b&gt;")));
    assert_eq!(first.get(6).and_then(|hints| hints.get("urgency")), Some(&Value::Byte(1)));
    assert_eq!(first.get(7), Some(&Value::I32(0)));
    let second = shown("one", true);
    assert_eq!((second.get(1), second.get(7)), (Some(&Value::U32(41)), Some(&Value::I32(5000))));
    assert_eq!(second.get(6).and_then(|hints| hints.get("urgency")), Some(&Value::Byte(0)));
    assert_eq!(shown("two", true).get(1), Some(&Value::U32(0)), "about something else");
}

#[test]
fn sleep_and_a_new_network_are_told() {
    let bus = TestBus::new();
    let service =
        bus.serve(&["org.freedesktop.login1", "org.freedesktop.NetworkManager"], |_| Vec::new());
    let (tell, news) = channel();
    let _watch = SystemWatch::new(&bus.socket, move |news| tell.send(news).unwrap_or_default());
    let sleep = |going| {
        service.say("org.freedesktop.login1.Manager", "PrepareForSleep", vec![Value::Bool(going)]);
    };
    let network = |state| {
        service.say("org.freedesktop.NetworkManager", "StateChanged", vec![Value::U32(state)]);
    };
    // Up, still up, down, up again; and waking is no news.
    network(70);
    network(70);
    network(20);
    sleep(false);
    sleep(true);
    network(70);
    let next = || news.recv_timeout(PATIENCE).expect("news");
    let heard = [next(), next(), next()];
    assert_eq!(heard, [SystemNews::NetworkUp, SystemNews::Sleeping, SystemNews::NetworkUp]);
    assert!(news.try_recv().is_err());
}

#[test]
fn a_strangers_sleep_is_not_heard() {
    let bus = TestBus::new();
    let _service = bus.serve(&["org.freedesktop.login1"], |_| Vec::new());
    let (tell, news) = channel();
    let _watch = SystemWatch::new(&bus.socket, move |news| tell.send(news).unwrap_or_default());
    let stranger = bus.serve(&[], |_| Vec::new());
    let sleeping = [Value::Bool(true)];
    stranger.press_on_all("org.freedesktop.login1.Manager", "PrepareForSleep", &sleeping);
    // Now it is somebody, and what it says comes after what it said before.
    stranger.take("org.freedesktop.NetworkManager");
    stranger.say("org.freedesktop.NetworkManager", "StateChanged", vec![Value::U32(70)]);
    assert_eq!(news.recv_timeout(PATIENCE), Ok(SystemNews::NetworkUp));
}
