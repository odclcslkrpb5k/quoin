//! `quoin`: the file manager.
//!
//! ```text
//! quoin [FOLDER]
//! quoin --select PATH...   (each in a window on its folder)
//! quoin --version
//! ```

use std::ffi::OsString;
use std::io::{self, Write as _};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use app::{AppReader, Clock, Icons, Installed, Message, Quoin, Setup, Sorry, Underway};
use base::lock;
use client::{Machines, Patience, Ssh, Times};
use desktop::{
    Devices, Folders, IconTheme, SYSTEM_BUS, SystemNews, SystemWatch, load_config, load_types,
    session_address,
};
use logic::{Place, Select, parse_selects};
use paranoid_ui::{AllInstalled, Options, Proxy, UiError, run};

/// This build, as `quoin-serve` on another machine has to have it too.
const BUILD: &str = match option_env!("GBK_VERSION") {
    Some(version) => version,
    None => "unset",
};
/// Which desktop file and icon are its own.
const APP_ID: &str = "io.github.odclcslkrpb5k.Quoin";
/// The theme that every other falls back to.
const THEME: &str = "hicolor";
/// The desktop's services are asked only once the first window is there. As long as in the C version.
const SERVICES_DELAY: Duration = Duration::from_millis(300);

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
        _ => Err("usage: quoin [FOLDER]\n       quoin --select PATH...   \
                  (each in a window on its folder)\n       quoin --version"
            .to_owned()),
    }
}

/// Watches the desktop's devices and the system, from a thread that lasts as long as the program:
/// asking them may take a while. Without them there are no devices, and lost connections come back by
/// themselves, only later.
fn watch_services(folders: Folders, machines: Arc<Machines>, proxy: Proxy<Message>) {
    let watch = move || {
        thread::sleep(SERVICES_DELAY);
        // If the program has ended, nobody wants to know.
        let up = proxy.clone();
        let system = SystemWatch::new(Path::new(SYSTEM_BUS), move |news| match news {
            SystemNews::Sleeping => machines.close_all(),
            SystemNews::NetworkUp => drop(up.send(Message::NetworkUp)),
        });
        let news = proxy.clone();
        let devices = session_address(&|name| std::env::var_os(name)).and_then(|address| {
            let tell = move |what| drop(news.send(Message::DriveNews(what)));
            Devices::watch(&address, &folders, tell).ok()
        });
        if let Some(devices) = devices {
            drop(proxy.send(Message::Drives(Arc::new(devices))));
        }
        let Ok(_system) = system else { return };
        loop {
            thread::park();
        }
    };
    drop(thread::Builder::new().name("services".to_owned()).spawn(watch));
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
    let name = name.as_deref().unwrap_or(THEME);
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
        match Icons::new(name, &folders, Arc::clone(&types), &AppReader::from_env(BUILD), tell) {
            Ok(icons) => Arc::new(icons),
            Err(error) => {
                say(&format!("quoin: {}", error.text));
                return ExitCode::FAILURE;
            }
        };
    let to_tell = Arc::clone(&proxy);
    let machines = Machines::new(Ssh::from_env(BUILD), Times::default(), move |host, state| {
        if let Some(proxy) = &*lock(&to_tell) {
            drop(proxy.send(Message::Machine(host.clone(), state.clone())));
        }
    });
    let clock = Clock::new(move || started.elapsed());
    let machines = Arc::new(machines);
    let underway = Underway::default();
    let jobs = underway.clone();
    let installed = Installed::new(AllInstalled::read);
    let setup = Setup { folders, config, types, icons, machines, clock, underway, installed };
    // The jobs are still here if the windows fail: a copy that was under way is finished.
    let ended = catch_unwind(AssertUnwindSafe(|| {
        run(Options::new(APP_ID), |program| {
            *lock(&proxy) = Some(program.proxy());
            watch_services(setup.folders.clone(), Arc::clone(&setup.machines), program.proxy());
            let bus = session_address(&|name| std::env::var_os(name));
            let mut quoin = Quoin::new(setup);
            quoin.watch_copies(program, Patience::default(), bus);
            quoin.follow_desktop(program);
            for start in starts {
                quoin.open(program, &start.folder, start.names)?;
            }
            Ok::<_, UiError>(quoin)
        })
    }));
    jobs.leave_alone();
    let ended = match ended {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(why)) => {
            say(&format!("quoin: {why}"));
            ExitCode::FAILURE
        }
        Err(_) => {
            // What the panic was has been printed, but whoever clicks on icons doesn't see that.
            let count = jobs.count();
            let said = run(Options::new(APP_ID), |program| Sorry::new(program, count));
            if let Err(why) = said {
                say(&format!("quoin: {why}"));
            }
            ExitCode::FAILURE
        }
    };
    jobs.wait();
    ended
}
