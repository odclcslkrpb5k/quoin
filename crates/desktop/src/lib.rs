//! What a desktop has besides windows: its folders, its applications and which of them opens what, and
//! its icons. Reads files, so it belongs on a worker thread, except where it says that it is quick.

mod applications;
mod associations;
mod devices;
mod folders;
mod icons;
mod labels;
mod notifier;
mod power;
mod settings;
mod volumes;

pub use applications::{App, Applications, Launch};
pub use devices::{Device, DeviceId, DeviceNews, Devices, End, Question, Reply, session_address};
pub use folders::Folders;
pub use icons::IconTheme;
pub use labels::{AppFile, Label, Labels};
pub use notifier::{Note, Notifier};
pub use power::{SYSTEM_BUS, SystemNews, SystemWatch};
pub use settings::{load_config, load_types, load_views, save_view};
pub use volumes::Removal;

use std::path::Path;

use base::{Error, Kind};

/// The most that is read of a file here. Lists of types and applications have some 100 KiB.
const FILE_MAX: u64 = 16 << 20;

/// A whole file; nothing if there is none.
///
/// # Errors
/// If it is there and can't be read, or is far too big.
fn read(path: &Path) -> Result<Option<Vec<u8>>, Error> {
    use std::io::Read as _;
    let failed = |why: &std::io::Error| match why.raw_os_error() {
        Some(errno) => Error::from_errno(errno),
        None => Error::new(Kind::Failed, why.to_string()),
    };
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(why) => return Err(failed(&why)),
    };
    let mut data = Vec::new();
    let taken = file.take(FILE_MAX.saturating_add(1)).read_to_end(&mut data);
    let taken = taken.map_err(|why| failed(&why))?;
    if u64::try_from(taken).is_ok_and(|taken| taken <= FILE_MAX) {
        Ok(Some(data))
    } else {
        Err(Error::new(Kind::Failed, "It is far too big"))
    }
}

/// A file's text, or nothing: for files that are as good as absent when they can't be read.
fn text(path: &Path) -> Option<String> {
    String::from_utf8(read(path).ok()??).ok()
}

/// Why there is no bus.
fn no_bus(why: &std::io::Error) -> Error {
    why.raw_os_error().map_or_else(|| Error::new(Kind::Failed, why.to_string()), Error::from_errno)
}

/// What the bus or a service refused, for the user.
fn refused(why: dbus::Refused) -> Error {
    Error::new(Kind::Failed, why.text)
}
