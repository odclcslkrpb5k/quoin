//! What the system says that matters to connections: it is about to sleep, or there is a network again.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use base::{Error, Kind};
use dbus::{Bus, Message, Value};

/// Where the system's bus is, unless `DBUS_SYSTEM_BUS_ADDRESS` says otherwise.
pub const SYSTEM_BUS: &str = "/run/dbus/system_bus_socket";
/// `NetworkManager`'s state from which the world can be reached.
const CONNECTED: u64 = 70;

/// What happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemNews {
    /// The machine sleeps in a moment: connections are better closed than found dead later.
    Sleeping,
    /// There is a network, and there was none, or another one: what was lost is worth a try now.
    NetworkUp,
}

/// Tells what happens until it is dropped.
#[derive(Debug)]
pub struct SystemWatch {
    _bus: Bus,
}

fn read(message: &Message, was_up: &AtomicBool) -> Option<SystemNews> {
    match (message.interface.as_str(), message.member.as_str(), message.body.first()?) {
        ("org.freedesktop.login1.Manager", "PrepareForSleep", Value::Bool(true)) => {
            Some(SystemNews::Sleeping)
        }
        ("org.freedesktop.NetworkManager", "StateChanged", state) => {
            let is_up = state.as_number()? >= CONNECTED;
            let was_up = was_up.swap(is_up, Ordering::Relaxed);
            (is_up && !was_up).then_some(SystemNews::NetworkUp)
        }
        _ => None,
    }
}

impl SystemWatch {
    /// `tell` gets the news on another thread. `address`: the system's bus.
    ///
    /// # Errors
    /// Without that bus. Connections still find out by themselves, only later.
    pub fn new(
        address: &Path,
        tell: impl Fn(SystemNews) + Send + Sync + 'static,
    ) -> Result<Self, Error> {
        let was_up = AtomicBool::new(false);
        let bus = Bus::connect(address, move |message| {
            if let Some(news) = message.as_ref().and_then(|message| read(message, &was_up)) {
                tell(news);
            }
        })?;
        for (sender, interface, member) in [
            ("org.freedesktop.login1", "org.freedesktop.login1.Manager", "PrepareForSleep"),
            ("org.freedesktop.NetworkManager", "org.freedesktop.NetworkManager", "StateChanged"),
        ] {
            let rule = format!(
                "type='signal',sender='{sender}',interface='{interface}',member='{member}'"
            );
            bus.follow(&rule).map_err(|refused| Error::new(Kind::Failed, refused.text))?;
        }
        Ok(Self { _bus: bus })
    }
}
