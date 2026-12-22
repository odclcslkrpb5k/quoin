//! Starting a program that goes on by itself: an application, a terminal, a script.

use std::ffi::{OsStr, OsString};
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;

use base::{Error, Kind};

use crate::group::shown;

/// For a thread that only waits.
const STACK: usize = 64 << 10;
/// What brings a program's first window to the front, by the desktop's standards. Ours were for us.
const TOKENS: [&str; 2] = ["DESKTOP_STARTUP_ID", "XDG_ACTIVATION_TOKEN"];

/// Starts `command`, a program and its arguments, in `folder`, with `environment` added to ours. It
/// has nothing to read, and goes on when Quoin ends. What it prints goes where Quoin's own does.
///
/// # Errors
/// What keeps it from starting, such as `NotFound`. Not what goes wrong with it later.
pub fn launch(
    command: &[OsString],
    folder: &Path,
    environment: &[(&str, &OsStr)],
) -> Result<u32, Error> {
    let Some((program, arguments)) = command.split_first() else {
        return Err(Error::new(Kind::InvalidArgument, "No program to run"));
    };
    let mut command = Command::new(program);
    command.args(arguments).current_dir(folder).stdin(Stdio::null());
    for name in TOKENS {
        command.env_remove(name);
    }
    command.envs(environment.iter().copied());
    // Its own group: Ctrl+C in the terminal that Quoin was started from isn't meant for it.
    command.process_group(0);
    let mut child = command.spawn().map_err(|why| {
        let error = why
            .raw_os_error()
            .map_or_else(|| Error::new(Kind::Failed, why.to_string()), Error::from_errno);
        error.during(&format!("Couldn't start {}", shown(&command)))
    })?;
    let id = child.id();
    // Somebody has to ask how it ended, or its number stays taken. If there can't be a thread for
    // that, it does until Quoin ends.
    let wait = move || drop(child.wait());
    drop(thread::Builder::new().name("launched".to_owned()).stack_size(STACK).spawn(wait));
    Ok(id)
}
