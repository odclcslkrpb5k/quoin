//! `quoin-next`: Quoin in Rust, beside the C version until it takes its place.
//!
//! ```text
//! quoin-next [FOLDER]
//! quoin-next --select PATH...   (each in a window on its folder)
//! quoin-next --version
//! ```

use std::ffi::OsString;
use std::io::{self, Write as _};
use std::path::Path;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use app::{Clock, Icons, Message, Quoin, Setup};
use base::lock;
use client::{Machines, Ssh, Times};
use desktop::{Folders, IconTheme, load_config, load_types};
use logic::{Place, Select, parse_selects};
use paranoid_ui::{Options, Proxy, UiError, run};

/// This build, as `quoin-serve` on another machine has to have it too.
const BUILD: &str = match option_env!("GBK_VERSION") {
    Some(version) => version,
    None => "unset",
};
/// Which desktop file and icon are its own.
const APP_ID: &str = "io.github.odclcslkrpb5k.Quoin";
/// The theme that every other falls back to.
const THEME: &str = "hicolor";

/// Says `what` on standard error. When that is gone too, there is nobody to tell.
fn say(what: &str) {
    drop(writeln!(io::stderr(), "{what}"));
}

/// The windows to open. The text of an error is what to say.
fn starts(args: &[OsString], current: &Path) -> Result<Vec<Select>, String> {
    let here = Place::here(current).ok_or("the current folder has no path")?;
    let one = |folder| vec![Select { folder, names: Vec::new() }];
    match args {
        [] => Ok(one(here)),
        [first, rest @ ..] if first == "--select" && !rest.is_empty() => {
            let machine = rustix::system::uname().nodename().to_string_lossy().into_owned();
            parse_selects(rest, &here, &machine)
        }
        [folder] if !folder.as_encoded_bytes().starts_with(b"-") => {
            here.join(Path::new(folder)).map(one).ok_or_else(|| "that isn't a folder".to_owned())
        }
        _ => Err("usage: quoin-next [FOLDER]\n       quoin-next --select PATH...   \
                  (each in a window on its folder)\n       quoin-next --version"
            .to_owned()),
    }
}

fn main() -> ExitCode {
    let started = Instant::now();
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if args == ["--version"] {
        let said = writeln!(io::stdout(), "quoin {BUILD}");
        return if said.is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }
    let starts = std::env::current_dir()
        .map_err(|why| format!("quoin: the current folder: {why}"))
        .and_then(|current| starts(&args, &current));
    let starts = match starts {
        Ok(starts) => starts,
        Err(why) => {
            say(&why);
            return ExitCode::from(2);
        }
    };
    let Some(folders) = Folders::from_environment(&|name| std::env::var_os(name)) else {
        say("quoin: HOME isn't set");
        return ExitCode::FAILURE;
    };
    let (config, problems) = load_config(&folders);
    for problem in problems {
        say(&format!("quoin: config: {problem}"));
    }
    let types = Arc::new(load_types(&folders, &config));
    let name = IconTheme::chosen(&folders);
    // The icons' thread is there before the program that it tells.
    let proxy: Arc<Mutex<Option<Proxy<Message>>>> = Arc::default();
    let to_tell = Arc::clone(&proxy);
    let tell = move || {
        if let Some(proxy) = &*lock(&to_tell) {
            // If the program has ended, nobody wants to know.
            drop(proxy.send(Message::IconsReady));
        }
    };
    let icons =
        match Icons::new(name.as_deref().unwrap_or(THEME), &folders, Arc::clone(&types), tell) {
            Ok(icons) => Arc::new(icons),
            Err(error) => {
                say(&format!("quoin: {}", error.text));
                return ExitCode::FAILURE;
            }
        };
    let machines = Machines::new(Ssh::from_env(BUILD), Times::default(), |_, _| {});
    let clock = Clock::new(move || started.elapsed());
    let machines = Arc::new(machines);
    let setup = Setup { folders, config, types, icons, machines, clock };
    let ended = run(Options::new(APP_ID), move |program| {
        *lock(&proxy) = Some(program.proxy());
        let mut quoin = Quoin::new(setup);
        quoin.follow_desktop(program);
        for start in starts {
            quoin.open(program, &start.folder, start.names)?;
        }
        Ok::<_, UiError>(quoin)
    });
    match ended {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            say(&format!("quoin: {why}"));
            ExitCode::FAILURE
        }
    }
}
