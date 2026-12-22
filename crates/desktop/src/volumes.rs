//! What the desktop's volume service (gvfs) says there is, as the list that Quoin shows. The service
//! decides which drives are worth showing and what they are called, as it does for every file manager
//! that uses GTK. Pure: values in, devices out.

use std::path::PathBuf;

use base::to_shown;
use dbus::Value;
use logic::file_path;

/// How a device is let go for good.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Removal {
    Eject,
    /// A drive that has nothing to eject: its port is switched off.
    PowerOff,
}

/// What does something with a device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Handles {
    /// The service's name on the bus. Empty for a mount that no volume belongs to.
    pub(crate) service: String,
    pub(crate) drive: String,
    pub(crate) volume: String,
    pub(crate) mount: String,
    /// Such as `mtp://Phone/`: it is opened by its address, not through the service.
    pub(crate) address: String,
}

/// One device, as the lists have it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Volume {
    pub(crate) name: String,
    /// Its folder, if it is mounted.
    pub(crate) root: Option<PathBuf>,
    pub(crate) can_mount: bool,
    pub(crate) can_unmount: bool,
    pub(crate) removal: Option<Removal>,
    pub(crate) handles: Handles,
}

/// `start-stop-type` of a drive that is switched off by stopping it.
const SHUTDOWN: u64 = 1;

/// One item of a list, with what is where in it.
#[derive(Clone, Copy)]
struct Item<'a>(&'a [Value]);

impl<'a> Item<'a> {
    fn text(self, at: usize) -> &'a str {
        self.0.get(at).and_then(Value::as_text).unwrap_or_default()
    }

    fn is(self, at: usize) -> bool {
        self.0.get(at).and_then(Value::as_bool).unwrap_or(false)
    }

    fn id(self) -> &'a str {
        self.text(0)
    }

    fn name(self) -> &'a str {
        self.text(1)
    }
}

/// `(ssssbbbbbbbbuasa{ss}sa{sv})`
mod drive {
    /// Has something to eject.
    pub(super) const CAN_EJECT: usize = 4;
    /// Can be stopped.
    pub(super) const CAN_STOP: usize = 11;
    /// What stopping it does: `SHUTDOWN` or others.
    pub(super) const STOP_TYPE: usize = 12;
    /// Its volumes' ids.
    pub(super) const VOLUMES: usize = 13;
    /// Where it goes among the others.
    pub(super) const SORT_KEY: usize = 15;
}

/// `(ssssssbbssa{ss}sa{sv})`
mod volume {
    /// Where it is found once mounted, for those that gvfs itself mounts.
    pub(super) const ADDRESS: usize = 5;
    /// Can be mounted by the user.
    pub(super) const CAN_MOUNT: usize = 6;
    /// Its drive's id, or nothing.
    pub(super) const DRIVE: usize = 8;
    /// Its mount's id, or nothing.
    pub(super) const MOUNT: usize = 9;
    /// Where it goes among the others.
    pub(super) const SORT_KEY: usize = 11;
    /// Whatever else there is, by name.
    pub(super) const MORE: usize = 12;
}

/// `(ssssssbsassa{sv})`
mod mount {
    /// The address of its folder.
    pub(super) const ROOT: usize = 5;
    /// Can be unmounted by the user.
    pub(super) const CAN_UNMOUNT: usize = 6;
    /// Its volume's id, or nothing.
    pub(super) const VOLUME: usize = 7;
    /// Where it goes among the others.
    pub(super) const SORT_KEY: usize = 9;
}

/// `(sossssssbay(aya{sv})ay)`: mounts of gvfs itself, such as phones and network folders.
mod foreign {
    /// For people.
    pub(super) const NAME: usize = 2;
    /// Is it for people at all?
    pub(super) const IS_SHOWN: usize = 8;
    /// Where files are found through it, on this machine.
    pub(super) const FOLDER: usize = 9;
    /// What it is of: a path, and options by name.
    pub(super) const PLACE: usize = 10;
}

/// The items of one list, in the order in which the service wants them.
fn items(list: Option<&Value>, sort_key: usize) -> Vec<Item<'_>> {
    let mut all: Vec<Item<'_>> =
        list.map_or(&[][..], Value::parts).iter().map(|item| Item(item.parts())).collect();
    all.sort_by_key(|item| item.text(sort_key));
    all
}

/// A name that was made up elsewhere, perhaps by whoever formatted the stick.
fn shown(name: &str) -> String {
    let name = to_shown(name.as_bytes());
    if name.trim_ascii().is_empty() { "Unnamed device".to_owned() } else { name }
}

/// A folder of gvfs itself: what it is of, and where files are found through it.
fn foreign_root<'a>(mounts: &'a [Value], address: &str) -> Option<Item<'a>> {
    let (scheme, rest) = address.split_once("://")?;
    let host = logic::unescape(rest.split('/').next()?)?;
    mounts.iter().map(|mount| Item(mount.parts())).find(|mount| {
        let Some([_, about]) = mount.0.get(foreign::PLACE).map(Value::parts) else { return false };
        let is =
            |name: &str, wanted: &[u8]| about.get(name).and_then(Value::as_bytes) == Some(wanted);
        is("type", scheme.as_bytes()) && is("host", &host)
    })
}

fn foreign_folder(mount: Item<'_>) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt as _;
    let path = mount.0.get(foreign::FOLDER)?.as_bytes().filter(|path| path.starts_with(b"/"))?;
    Some(PathBuf::from(std::ffi::OsString::from_vec(path.to_vec())))
}

/// All devices: drives with their volumes, then volumes without a drive, then mounts without a
/// volume. `services` are the answers to `List` with the services' names, `foreign` is the answer to
/// `ListMounts`. A drive without volumes, such as an empty card reader, is nothing to open.
pub(crate) fn volumes(services: &[(String, Vec<Value>)], foreign: &[Value]) -> Vec<Volume> {
    let mut all = Vec::new();
    for (service, lists) in services {
        let drives = items(lists.first(), drive::SORT_KEY);
        let volumes = items(lists.get(1), volume::SORT_KEY);
        let mounts = items(lists.get(2), mount::SORT_KEY);
        let of_drives = drives.iter().flat_map(|drive| {
            let own = drive.0.get(drive::VOLUMES).map_or(&[][..], Value::parts);
            let is_own =
                |volume: &&Item<'_>| own.iter().any(|id| id.as_text() == Some(volume.id()));
            volumes.iter().filter(is_own).map(|volume| (Some(*drive), Some(*volume)))
        });
        let has_drive = |volume: &&Item<'_>| {
            drives.iter().any(|drive| drive.id() == volume.text(volume::DRIVE))
        };
        let others = volumes.iter().filter(|volume| !has_drive(volume));
        let pairs = of_drives.chain(others.map(|volume| (None, Some(*volume))));
        let with_mount = pairs.map(|(drive, volume)| {
            let id = volume.map_or("", |volume| volume.text(volume::MOUNT));
            (drive, volume, mounts.iter().find(|mount| !id.is_empty() && mount.id() == id).copied())
        });
        let has_volume = |mount: &&Item<'_>| {
            volumes.iter().any(|volume| volume.id() == mount.text(mount::VOLUME))
        };
        let loose = mounts.iter().filter(|mount| !has_volume(mount));
        let every = with_mount.chain(loose.map(|mount| (None, None, Some(*mount))));
        all.extend(
            every.filter_map(|(drive, volume, mount)| one(service, drive, volume, mount, foreign)),
        );
    }
    // What no service has a volume for: network folders.
    let known: Vec<PathBuf> =
        all.iter().filter_map(|volume: &Volume| volume.root.clone()).collect();
    let loose = foreign.iter().map(|mount| Item(mount.parts()));
    all.extend(loose.filter(|mount| mount.is(foreign::IS_SHOWN)).filter_map(|mount| {
        let root = foreign_folder(mount).filter(|root| !known.contains(root))?;
        Some(Volume {
            name: shown(mount.text(foreign::NAME)),
            can_mount: false,
            can_unmount: true,
            removal: None,
            handles: Handles {
                service: String::new(),
                drive: String::new(),
                volume: String::new(),
                mount: String::new(),
                address: logic::file_uri(&root),
            },
            root: Some(root),
        })
    }));
    all
}

fn one(
    service: &str,
    drive: Option<Item<'_>>,
    volume: Option<Item<'_>>,
    mount: Option<Item<'_>>,
    foreign: &[Value],
) -> Option<Volume> {
    let address = volume.map_or("", |volume| {
        let by_service = volume.0.get(volume::MORE).and_then(|more| more.get("always-call-mount"));
        let is_ours = by_service.and_then(Value::as_bool).unwrap_or(false);
        if is_ours { "" } else { volume.text(volume::ADDRESS) }
    });
    let elsewhere = foreign_root(foreign, address);
    let root = mount.and_then(|mount| file_path(mount.text(mount::ROOT)));
    let root = root.or_else(|| elsewhere.and_then(foreign_folder));
    let is_mounted = mount.is_some() || elsewhere.is_some();
    let removal = drive.and_then(|drive| {
        let stops = drive.0.get(drive::STOP_TYPE).and_then(Value::as_number) == Some(SHUTDOWN);
        if drive.is(drive::CAN_EJECT) {
            Some(Removal::Eject)
        } else {
            (drive.is(drive::CAN_STOP) && stops).then_some(Removal::PowerOff)
        }
    });
    let id = |item: Option<Item<'_>>| item.map_or(String::new(), |item| item.id().to_owned());
    let found = Volume {
        name: shown(mount.or(volume)?.name()),
        root,
        can_mount: !is_mounted && volume.is_some_and(|volume| volume.is(volume::CAN_MOUNT)),
        can_unmount: elsewhere.is_some() || mount.is_some_and(|mount| mount.is(mount::CAN_UNMOUNT)),
        removal,
        handles: Handles {
            service: service.to_owned(),
            drive: id(drive),
            volume: id(volume),
            mount: id(mount),
            address: address.to_owned(),
        },
    };
    let is_useful =
        found.root.is_some() || found.can_mount || found.can_unmount || found.removal.is_some();
    is_useful.then_some(found)
}

/// The mounts that go with an ejected drive, or the volume alone.
pub(crate) fn roots_gone_with(all: &[Volume], one: &Volume, is_removal: bool) -> Vec<PathBuf> {
    let is_same_drive = |other: &&Volume| {
        *other == one
            || is_removal
                && !one.handles.drive.is_empty()
                && other.handles.drive == one.handles.drive
                && other.handles.service == one.handles.service
    };
    let mut roots: Vec<PathBuf> =
        all.iter().filter(is_same_drive).filter_map(|volume| volume.root.clone()).collect();
    roots.dedup();
    roots
}
