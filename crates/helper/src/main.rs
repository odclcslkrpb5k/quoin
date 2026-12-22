//! `quoin-appimage`: reads an `AppImage`'s name, version and icon for Quoin's Icons view, in a
//! process of its own. It never runs the `AppImage`, and once it has opened the file it can only
//! read that, write its answer and exit: the kernel kills it for anything else ([`confine`]).
//!
//! ```text
//! quoin-appimage PATH SIZE    describe PATH on stdout, its icon at most SIZE px square
//! quoin-appimage --version
//! ```
//!
//! The answer, to Quoin on the same machine: `QUOIN-APPIMAGE 1\n`, then u32 little-endian lengths
//! each followed by their bytes: the name, the version (UTF-8, either may be empty), then u32 width
//! and height (0 for no icon) and width * height ARGB32 pixels, premultiplied, in this machine's
//! byte order. Exit status 0: it is an `AppImage`; 1: it isn't, or can't be read; 2: bad arguments.

mod confine;

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Write};
use std::mem::ManuallyDrop;
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::process::ExitCode;

use formats::{appimage, picture};
use squashfs::ReadAt;

/// What the answer starts with: src/appimage-out.h, `GBK_APPIMAGE_OUT_MAGIC`.
const MAGIC: &[u8] = b"QUOIN-APPIMAGE 1\n";
/// The largest icon given, in pixels either way: `GBK_APPIMAGE_OUT_ICON_MAX`.
const SIDE_MAX: u32 = 256;

#[derive(Debug)]
struct Source<'a>(&'a File);

impl ReadAt for Source<'_> {
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> bool {
        self.0.read_exact_at(buf, offset).is_ok()
    }
}

/// Says `what` on standard error. When that is gone too, the exit status still says it.
fn say(what: &str) {
    drop(writeln!(io::stderr(), "{what}"));
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [only] if only == "--version" => {
            let version = option_env!("GBK_VERSION").unwrap_or("unset");
            match writeln!(io::stdout(), "quoin-appimage {version}") {
                Ok(()) => ExitCode::SUCCESS,
                Err(_gone) => ExitCode::FAILURE,
            }
        }
        [path, side] if let Some(side) = parse_side(side) => match describe(path, side) {
            Ok(()) => ExitCode::SUCCESS,
            Err(why) => {
                say(&format!("quoin-appimage: {why}"));
                ExitCode::FAILURE
            }
        },
        _ => {
            say(&format!("usage: quoin-appimage PATH SIZE (1 to {SIDE_MAX})"));
            ExitCode::from(2)
        }
    }
}

/// A whole number from 1 to [`SIDE_MAX`], in digits alone (parsing would take a sign as well).
fn parse_side(arg: &OsStr) -> Option<u32> {
    let digits = arg.to_str().filter(|s| s.bytes().all(|b| b.is_ascii_digit()))?;
    digits.parse().ok().filter(|side| (1..=SIDE_MAX).contains(side))
}

fn describe(path: &OsStr, side: u32) -> Result<(), String> {
    confine::limit().map_err(|e| format!("can't limit itself: {e}"))?;
    // Without NONBLOCK, opening a pipe would wait for someone to write to it.
    let flags = libc::O_NONBLOCK | libc::O_NOCTTY;
    let file = File::options().read(true).custom_flags(flags).open(path);
    // Never closed: this process ends first, and closing isn't among what it may still do.
    let file = ManuallyDrop::new(file.map_err(|e| format!("can't read it: {e}"))?);
    let about = file.metadata().map_err(|e| format!("can't read it: {e}"))?;
    if !about.is_file() {
        return Err("not a file".to_owned());
    }
    confine::lock(&file).map_err(|e| format!("can't confine itself: {e}"))?;

    // From here on, a stranger's bytes.
    let found = appimage::read(Source(&file), about.len()).map_err(|e| e.to_string())?;
    // The one part that is mostly other people's code: a panic there costs the icon alone.
    let icon = found
        .icon
        .as_deref()
        .and_then(|bytes| std::panic::catch_unwind(|| picture::icon(bytes, side)).ok().flatten());
    let answer = answer(&found, icon.as_ref()).ok_or("an answer too long")?;
    let mut out = io::stdout();
    out.write_all(&answer).and_then(|()| out.flush()).map_err(|e| format!("can't answer: {e}"))
}

fn answer(found: &appimage::About, icon: Option<&picture::Picture>) -> Option<Vec<u8>> {
    let mut out = MAGIC.to_vec();
    for text in [&found.name, &found.version] {
        let text = text.as_deref().unwrap_or_default();
        out.extend(u32::try_from(text.len()).ok()?.to_le_bytes());
        out.extend(text.as_bytes());
    }
    let (width, height) = icon.map_or((0, 0), |icon| (icon.width, icon.height));
    out.extend(width.to_le_bytes());
    out.extend(height.to_le_bytes());
    out.extend(icon.iter().flat_map(|icon| &icon.pixels).flat_map(|pixel| pixel.to_ne_bytes()));
    Some(out)
}
