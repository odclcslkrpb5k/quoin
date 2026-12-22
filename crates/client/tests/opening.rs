//! Opening files, with applications and an ssh of the test's own.
#![expect(clippy::expect_used, reason = "a failure here is a failed test")]

use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use base::Kind;
use client::{Ssh, Starter};
use desktop::{Applications, Folders};
use logic::{Action, Config, Host, Item, ItemKind, Place};

/// So that tests in one process don't share a folder.
static MADE: AtomicU32 = AtomicU32::new(0);

const CONFIG: &str = "\
[General]
TerminalRun=env IN_TERMINAL=yes %c
[Interpreters]
sh=sh
[Action all]
Name=All
Types=*
Command=NOTE %F
[Action each]
Name=Each
Types=*
Command=NOTE %f
";

struct Desk {
    root: PathBuf,
    config: Config,
    apps: Applications,
    ssh: Ssh,
}

impl Drop for Desk {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.root).unwrap_or_default();
    }
}

/// The same path on another machine.
fn there(item: &Item) -> Item {
    let host = Host::new("ws").expect("a host");
    let place = Place::there(&host, item.place.as_local().expect("here")).expect("a place");
    Item { place, ..item.clone() }
}

fn program(path: &Path, script: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{script}\n")).expect("written");
    std::fs::set_permissions(path, PermissionsExt::from_mode(0o755)).expect("ours");
}

impl Desk {
    fn new() -> Self {
        let number = MADE.fetch_add(1, Ordering::Relaxed);
        let name = format!("quoin-opening-{}-{number}", std::process::id());
        let root = std::env::temp_dir().join(name);
        std::fs::create_dir_all(root.join(".local/share/applications")).expect("a folder");
        // Each run is a file of its own with a line for each argument.
        let script = format!(
            "f=$(mktemp '{0}/.new.XXXXXX'); printf '%s\\n' \"$IN_TERMINAL\" \"$PWD\" \"$@\" > $f; \
             mv $f '{0}/ran.'${{f##*.}}",
            root.display()
        );
        let note = root.join("note");
        program(&note, &script);
        for (id, terminal) in [("viewer", false), ("console", true)] {
            let text = format!(
                "[Desktop Entry]\nType=Application\nName={id}\nExec={} {id} %F\nTerminal={terminal}\n",
                note.display()
            );
            let file = root.join(format!(".local/share/applications/{id}.desktop"));
            std::fs::write(file, text).expect("written");
        }
        std::fs::create_dir_all(root.join(".config")).expect("a folder");
        let list = "[Default Applications]\ntext/plain=viewer.desktop\nimage/png=viewer.desktop\n\
                    text/x-log=console.desktop\n";
        std::fs::write(root.join(".config/mimeapps.list"), list).expect("written");
        let home = root.clone().into_os_string();
        let folders = Folders::from_environment(&|name| (name == "HOME").then(|| home.clone()));
        let config = CONFIG.replace("NOTE", &note.display().to_string());
        let config = Config::parse(config.as_bytes(), &root).expect("a configuration");
        let command = vec![note.into_os_string(), OsString::from("ssh")];
        let ssh = Ssh { command, serve: None, build: "b".to_owned() };
        Self { root, config, apps: Applications::load(&folders.expect("a home")), ssh }
    }

    fn starter(&self) -> Starter<'_> {
        let Self { config, apps, ssh, root } = self;
        Starter { config, apps, ssh, home: root, environment: &[] }
    }

    fn place(&self, name: &str) -> Place {
        Place::here(&self.root.join(name)).expect("a place")
    }

    fn item(&self, name: &str, type_name: &str) -> Item {
        std::fs::write(self.root.join(name), "").expect("written");
        Item {
            place: self.place(name),
            shown: name.to_owned(),
            type_name: type_name.to_owned(),
            kind: ItemKind::File { is_executable: false },
            is_script: false,
        }
    }

    fn action(&self, name: &str) -> &Action {
        self.config.actions.iter().find(|action| action.name == name).expect("an action")
    }

    /// What `count` runs were told, in order of their words. No more than those come.
    fn ran(&self, count: usize) -> Vec<Vec<String>> {
        let end = Instant::now().checked_add(Duration::from_secs(10)).expect("soon");
        loop {
            let files = std::fs::read_dir(&self.root).expect("a folder").flatten();
            let files = files.map(|file| file.path());
            let is_run = |path: &PathBuf| path.to_string_lossy().contains("/ran.");
            let files: Vec<PathBuf> = files.filter(is_run).collect();
            if files.len() >= count {
                std::thread::sleep(Duration::from_millis(100));
                let read = |path: &PathBuf| {
                    let text = std::fs::read_to_string(path).expect("written");
                    std::fs::remove_file(path).expect("ours");
                    text.lines().map(str::to_owned).collect()
                };
                let mut all: Vec<Vec<String>> = files.iter().map(read).collect();
                assert_eq!(all.len(), count, "{all:?}");
                all.sort();
                return all;
            }
            assert!(Instant::now() < end, "only {} ran", files.len());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn at(&self, name: &str) -> String {
        self.root.join(name).display().to_string()
    }
}

#[test]
fn files_of_one_application_open_together() {
    let desk = Desk::new();
    let items = [
        desk.item("-rf.txt", "text/plain"),
        desk.item("a b.png", "image/png"),
        desk.item("c.log", "text/x-log"),
    ];
    desk.starter().open(&items).expect("opened");
    let home = desk.root.display().to_string();
    let viewer = ["", &home, "viewer", &desk.at("-rf.txt"), &desk.at("a b.png")].map(str::to_owned);
    let console = ["yes", &home, "console", &desk.at("c.log")].map(str::to_owned);
    assert_eq!(desk.ran(2), [viewer.to_vec(), console.to_vec()]);

    let none = desk.item("x", "application/x-nothing");
    let why =
        desk.starter().open(&[desk.item("d", "text/plain"), none]).expect_err("no application");
    assert_eq!(why.kind, Kind::NotFound);
    assert_eq!(why.text, "No application is set to open \"x\" (application/x-nothing)");
    assert_eq!(desk.ran(0).len(), 0, "then none is opened");
}

#[test]
fn scripts_and_actions_run() {
    let desk = Desk::new();
    let folder = Place::here(&desk.root).expect("a place");
    let here = desk.root.display().to_string();
    program(&desk.root.join("run me"), &format!("exec '{}' direct", desk.at("note")));
    let direct = Item { kind: ItemKind::File { is_executable: true }, ..desk.item("other", "x/y") };
    let direct = Item { place: desk.place("run me"), ..direct };
    let script = Item { is_script: true, ..desk.item("cold.sh", "x/y") };
    std::fs::write(desk.root.join("cold.sh"), format!("'{}' cold", desk.at("note")))
        .expect("written");
    desk.starter().run(&direct, false, &folder).expect("run");
    desk.starter().run(&script, true, &folder).expect("run");
    let words = |words: &[&str]| words.iter().map(|&word| word.to_owned()).collect::<Vec<_>>();
    assert_eq!(desk.ran(2), [words(&["", &here, "direct"]), words(&["yes", &here, "cold"])]);
    let text = desk.item("text", "text/plain");
    let why = desk.starter().run(&text, false, &folder).expect_err("it is only text");
    assert_eq!(why.text, "text can't be executed");

    let two = [desk.item("a;b", "x/y"), desk.item("c d", "x/y")];
    let (a, b) = (desk.at("a;b"), desk.at("c d"));
    desk.starter().act(desk.action("All"), &two, &folder).expect("run");
    assert_eq!(desk.ran(1), [words(&["", &here, &a, &b])]);
    desk.starter().act(desk.action("Each"), &two, &folder).expect("run");
    assert_eq!(desk.ran(2), [words(&["", &here, &a]), words(&["", &here, &b])]);

    // The default terminal isn't there in a test.
    assert!(desk.starter().terminal(&folder).is_err());
}

#[test]
fn nothing_of_another_machine_is_started_here() {
    let desk = Desk::new();
    let here = Place::here(&desk.root).expect("a place");
    let text = there(&desk.item("remote.txt", "text/plain"));
    let program = Item { kind: ItemKind::File { is_executable: true }, ..text.clone() };
    let folder = there(&desk.item("x", "")).place;
    let starter = desk.starter();
    for result in [
        starter.open(std::slice::from_ref(&text)),
        starter.run(&program, false, &here),
        starter.run(&Item { place: desk.place("x"), ..program.clone() }, true, &folder),
        starter.act(desk.action("All"), &[text], &here),
        starter.act(desk.action("All"), &[], &folder),
    ] {
        let why = result.expect_err("it isn't here");
        assert_eq!(why.kind, Kind::NotSupported);
        assert!(why.text.ends_with(" is on another machine: not possible there yet"), "{why:?}");
    }
    assert_eq!(desk.ran(0).len(), 0);
}

#[test]
fn a_terminal_goes_to_another_machine() {
    let desk = Desk::new();
    let host = Host::new("ws").expect("a host");
    let odd = Place::there(&host, Path::new("/srv/x';rm -rf ~;'")).expect("a place");
    desk.starter().terminal(&odd).expect("opened");
    let home = desk.root.display().to_string();
    // The folder is in hexadecimal digits: no shell can read it as anything else.
    let hex = "2f7372762f78273b726d202d7266207e3b27";
    let shell = [
        "yes",
        &home,
        "ssh",
        "-t",
        "--",
        "ws",
        ".cache/quoin/serve/b/quoin-serve",
        "--shell-at",
        hex,
    ];
    assert_eq!(desk.ran(1), [shell.map(str::to_owned).to_vec()]);
    desk.starter().log_in(&host).expect("opened");
    let log_in = ["yes", &home, "ssh", "-o", "AddKeysToAgent=yes", "--", "ws", "true"];
    assert_eq!(desk.ran(1), [log_in.map(str::to_owned).to_vec()]);
}
