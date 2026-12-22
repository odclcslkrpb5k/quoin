//! A terminal's login shell in a folder.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

use crate::say;

/// The status for a shell that can't be started, as shells have it.
const NOT_STARTED: u8 = 127;

/// The path that lowercase hexadecimal stands for; `None` if it is no such thing, or no path.
fn from_hex(hex: &OsStr) -> Option<OsString> {
    let digit = |digit: u8| match digit {
        b'0'..=b'9' => digit.checked_sub(b'0'),
        b'a'..=b'f' => digit.checked_sub(b'a')?.checked_add(10),
        _ => None,
    };
    let (pairs, rest) = hex.as_bytes().as_chunks::<2>();
    let bytes = pairs.iter().map(|&[high, low]| {
        let byte = digit(high)?.checked_mul(16)?.checked_add(digit(low)?)?;
        (byte != 0).then_some(byte)
    });
    let bytes: Vec<u8> = bytes.collect::<Option<_>>()?;
    (rest.is_empty() && !bytes.is_empty()).then(|| OsString::from_vec(bytes))
}

/// The user's: what `SHELL` says, or else the system's list of users.
fn login_shell() -> PathBuf {
    let shell = std::env::var_os("SHELL").map(PathBuf::from);
    let shell = shell.filter(|shell| shell.is_absolute()).or_else(|| {
        programs::account(rustix::process::getuid().as_raw())
            .map(|account| account.shell)
            .filter(|shell| shell.is_absolute())
    });
    shell.unwrap_or_else(|| PathBuf::from("/bin/sh"))
}

/// Becomes that shell. Gives an exit status only if it can't.
pub(crate) fn start_at(hex: &OsStr) -> ExitCode {
    let Some(folder) = from_hex(hex) else {
        say("--shell-at needs a hex-encoded folder");
        return ExitCode::from(2);
    };
    if let Err(why) = std::env::set_current_dir(folder) {
        say(&format!("can't open that folder ({why}); starting in your home folder"));
    }
    let shell = login_shell();
    // A login shell, by the convention that every shell knows: its name starts with a dash.
    let mut name = OsString::from("-");
    name.push(shell.file_name().unwrap_or(shell.as_os_str()));
    let why = Command::new(&shell).arg0(name).exec();
    say(&format!("can't start the shell: {why}"));
    ExitCode::from(NOT_STARTED)
}
