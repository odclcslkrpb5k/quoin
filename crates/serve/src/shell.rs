//! A terminal's login shell in a folder.

use std::ffi::{OsStr, OsString};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

use base::from_hex;

use crate::say;

/// The status for a shell that can't be started, as shells have it.
const NOT_STARTED: u8 = 127;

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
