//! `AppImage`s of type 2: an ELF program with a squashfs image straight after it.

use std::fmt;

use squashfs::{Image, ReadAt};

use crate::appstream::{self, Found};
use crate::desktop;

/// How much of the start of the file [`image_offset`] needs: a 64-bit ELF header. A 32-bit one is
/// shorter, but no program is, so asking for this much refuses nothing real.
pub const HEADER_LEN: usize = 64;

/// The `N` bytes at `at`, when they are there.
fn field<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..)?.first_chunk().copied()
}

/// Where the image starts in an `AppImage` of `size` bytes that begins with `header`: where the
/// program ends, which is after its section headers. `None` when it isn't an `AppImage` of type 2,
/// or when nothing follows the program.
#[must_use]
pub fn image_offset(header: &[u8; HEADER_LEN], size: u64) -> Option<u64> {
    // Little-endian (the 1), and the AppImage mark in the padding of the ELF identification.
    let [0x7f, b'E', b'L', b'F', class, 1, _, _, b'A', b'I', 2, ..] = header else {
        return None;
    };
    // Where the section headers are, how long each is, and how many: e_shoff, e_shentsize, e_shnum.
    let (table, length, count) = match class {
        1 => (u64::from(u32::from_le_bytes(field(header, 0x20)?)), 0x2e, 0x30),
        2 => (u64::from_le_bytes(field(header, 0x28)?), 0x3a, 0x3c),
        _ => return None,
    };
    let length = u64::from(u16::from_le_bytes(field(header, length)?));
    let count = u64::from(u16::from_le_bytes(field(header, count)?));
    let end = table.checked_add(length.checked_mul(count)?)?;
    (end < size).then_some(end)
}

/// The most read of a `.desktop` file, in bytes. Real ones are a few KiB.
const DESKTOP_MAX: usize = 64 << 10;
/// The most read of an icon file, in bytes: room for a 1024-pixel PNG.
const ICON_MAX: usize = 4 << 20;
/// The most read of an application's metadata, in bytes. Long lists of releases reach 100 KiB.
const METAINFO_MAX: usize = 256 << 10;
/// The longest name or version given, in characters: more than an icon view can show.
const TEXT_MAX: usize = 200;

/// What an `AppImage` says about itself. Any of it may be missing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    /// The name in its `.desktop` file.
    pub name: Option<String>,
    /// The version in its `.desktop` file, or else the newest release in its `AppStream` metadata.
    pub version: Option<String>,
    /// Its icon's file, not decoded: a stranger's bytes.
    pub icon: Option<Vec<u8>>,
}

/// Why a file has nothing to say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// It isn't an `AppImage` of type 2.
    NotAnAppImage,
    /// It is marked as one, and the image in it can't be read.
    Image(squashfs::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAnAppImage => f.write_str("Not an AppImage"),
            Self::Image(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

/// What the `AppImage` of `size` bytes read through `source` says about itself.
///
/// # Errors
///
/// When it isn't one, or its image or the top folder in that can't be read. Whatever else is
/// missing or damaged is only left out.
pub fn read<R: ReadAt>(mut source: R, size: u64) -> Result<About, Error> {
    let mut header = [0; HEADER_LEN];
    let offset = source
        .read_at(0, &mut header)
        .then(|| image_offset(&header, size))
        .flatten()
        .ok_or(Error::NotAnAppImage)?;
    let mut image = Image::open(source, offset, size).map_err(Error::Image)?;
    let names = image.root_names().map_err(Error::Image)?;

    let mut about = About::default();
    let mut icon_name = None;
    // The first .desktop file at the top; an AppImage has one.
    let id = names.iter().find_map(|name| name.strip_suffix(b".desktop"));
    if let Some(id) = id {
        if let Ok(text) = image.read(&[id, b".desktop"].concat(), DESKTOP_MAX) {
            let [name, version, icon] =
                desktop::entry(&text, ["Name", "X-AppImage-Version", "Icon"]);
            about.name = name.as_deref().and_then(for_showing);
            about.version = version.as_deref().and_then(for_showing);
            icon_name = icon;
        }
        if about.version.is_none() && !id.is_empty() {
            about.version = released_version(&mut image, id);
        }
    }
    about.icon = image.read(b".DirIcon", ICON_MAX).ok();
    if about.icon.is_none() {
        about.icon = icon_name.and_then(|name| icon_named(&mut image, &name));
    }
    Ok(about)
}

/// Text to show on one line: control characters as spaces, trimmed, and not too long.
fn for_showing(raw: &str) -> Option<String> {
    let line: String = raw.chars().map(|c| if c < ' ' { ' ' } else { c }).collect();
    let line: String = line.trim_matches(' ').chars().take(TEXT_MAX).collect();
    (!line.is_empty()).then_some(line)
}

/// The newest version in the metadata of the application `id`, in the places it may be.
fn released_version<R: ReadAt>(image: &mut Image<R>, id: &[u8]) -> Option<String> {
    let places: [(&[u8], &[u8]); 3] = [
        (b"usr/share/metainfo/", b".metainfo.xml"),
        (b"usr/share/metainfo/", b".appdata.xml"),
        (b"usr/share/appdata/", b".appdata.xml"),
    ];
    for (folder, ending) in places {
        let Ok(xml) = image.read(&[folder, id, ending].concat(), METAINFO_MAX) else {
            continue;
        };
        match appstream::version(&xml) {
            Found::Version(version) => return for_showing(&version),
            Found::Nothing => return None,
            Found::Broken => {}
        }
    }
    None
}

/// The icon file at the top that the `.desktop` file's `Icon` names.
fn icon_named<R: ReadAt>(image: &mut Image<R>, name: &str) -> Option<Vec<u8>> {
    if name.is_empty() || name.contains('/') {
        return None;
    }
    [".png", ".svg"]
        .iter()
        .find_map(|end| image.read([name, end].concat().as_bytes(), ICON_MAX).ok())
}
