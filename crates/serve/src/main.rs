//! `quoin-serve`: Quoin's other end. The window's machine runs it here over ssh, and talks to it
//! through its standard input and output (docs/remote-plan.md; the crate `proto`).
//!
//! ```text
//! quoin-serve                  serve until standard input closes
//! quoin-serve --shell-at HEX   start a login shell in the folder whose path is HEX: the bytes in
//!                              hexadecimal, so that no name reaches a shell's parser on its way
//! quoin-serve --version
//! ```
//!
//! Exit status: 0 when the other end closed; 1: it couldn't be set up, or Linux is too old; 2: bad arguments; 3: the other
//! end said something that Quoin wouldn't; 4: nothing was heard of it for a while.

mod kernel;
mod server;
mod shell;

use std::ffi::OsString;
use std::io::{self, Write};
use std::process::ExitCode;

/// The git hash it was built from.
const BUILD: &str = match option_env!("GBK_VERSION") {
    Some(build) => build,
    None => "unset",
};

/// Says `what` on standard error. When that is gone too, the exit status still says it.
fn say(what: &str) {
    drop(writeln!(io::stderr(), "quoin-serve: {what}"));
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [] => match kernel::refusal(rustix::system::uname().release()) {
            None => server::serve(BUILD),
            Some(why) => {
                say(&why);
                ExitCode::FAILURE
            }
        },
        [only] if only == "--version" => {
            let said =
                writeln!(io::stdout(), "quoin-serve {BUILD} (protocol {}, Rust)", proto::VERSION);
            if said.is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
        }
        [option, folder] if option == "--shell-at" => shell::start_at(folder),
        _ => {
            drop(writeln!(io::stderr(), "usage: quoin-serve [--shell-at HEX | --version]"));
            ExitCode::from(2)
        }
    }
}
