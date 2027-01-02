//! The window without a display: real folders and threads, and events as the toolkit has them.
//! The scenarios are those of the C version's tests/test-window.c.
#![expect(clippy::expect_used, reason = "a failure here is a failed test")]

use std::cell::RefCell;
use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use app::{
    After, AppReader, At, Clock, DriveAct, Drives, Icons, Installed, Message, News, Quoin, Seen,
    Setup, StatusLine, Then, Underway,
};
use base::{Error, Kind, lock};
use client::{EditNews, Edited, Ended, Machines, Met, Patience, Ssh, State, Times};
use desktop::{
    Device, DeviceId, DeviceNews, End, Folders, Question, Removal, Reply, load_config, load_types,
};
use logic::{Host, Place};
use paranoid_ui::View as _;
use paranoid_ui::theme::CLASSIC;
use paranoid_ui::{
    Action, AllInstalled, Application, Canvas, ClipboardAsk, Desktop, DragEnd, DragOver, Embed,
    EmbedFile, EmbedNews, Event, FontFiles, Fonts, Got, Installed as EmbedApp, Key, Modifiers,
    MouseButton, Offer, Order, Point, Program, Proxy, Rect, Refused, Selection, Size, TextSize,
    Want, WindowId,
};
use view::{Item, Update};

/// So that tests in one process don't share a folder.
static MADE: AtomicU32 = AtomicU32::new(0);

const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const CTRL: Modifiers = Modifiers { ctrl: true, ..PLAIN };
const SHIFT: Modifiers = Modifiers { shift: true, ..PLAIN };
const CTRL_SHIFT: Modifiers = Modifiers { shift: true, ..CTRL };
const ALT: Modifiers = Modifiers { alt: true, ..PLAIN };
const SIZE: Size = Size::new(700, 440);
/// How long something may take that happens on other threads.
const PATIENCE: Duration = Duration::from_secs(10);

struct Desk {
    root: PathBuf,
    program: Program<Message>,
    quoin: Quoin,
    canvas: Canvas,
    underway: Underway,
    /// What the window system was asked for, all but the clipboard.
    orders: Vec<Order>,
    clipboard: Offer,
    /// The applications for tabs.
    installed: Rc<RefCell<AllInstalled>>,
}

impl Drop for Desk {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).unwrap_or_default();
    }
}

/// "a/" is a folder, ".x" hidden; a file has five bytes.
fn make(root: &Path, names: &[&str]) {
    for name in names {
        let path = root.join(name);
        if name.ends_with('/') {
            fs::create_dir_all(path).expect("a folder");
        } else {
            fs::write(path, "hello").expect("a file");
        }
    }
}

fn fonts() -> Fonts {
    let read = |style: &str| {
        let folder = Path::new("/usr/share/fonts/truetype/liberation");
        fs::read(folder.join(format!("LiberationSans-{style}.ttf"))).expect("a font")
    };
    let (regular, bold) = (read("Regular"), read("Bold"));
    let (italic, bold_italic) = (read("Italic"), read("BoldItalic"));
    let files =
        FontFiles { regular: &regular, bold: &bold, italic: &italic, bold_italic: &bold_italic };
    Fonts::from_files(files, TextSize::pixels(13)).expect("fonts")
}

/// A home with an application, icons and types, and beside it the folder "files".
fn furnish(root: &Path, config: &str) {
    make(root, &["home/", "files/"]);
    let share = root.join("home/.local/share");
    let (icons, mime) = (share.join("icons/hicolor/48x48/mimetypes"), share.join("mime"));
    for folder in [&icons, &mime, &share.join("applications"), &root.join("home/.config/quoin")] {
        fs::create_dir_all(folder).expect("a folder");
    }
    let theme = "[Icon Theme]\nName=Hicolor\nDirectories=48x48/mimetypes\n\
                 [48x48/mimetypes]\nSize=48\nType=Fixed\n";
    fs::write(share.join("icons/hicolor/index.theme"), theme).expect("written");
    fs::write(icons.join("inode-directory.png"), include_bytes!("icons/folder.png"))
        .expect("written");
    fs::write(icons.join("text-x-generic.png"), include_bytes!("icons/page.png")).expect("written");
    fs::write(mime.join("globs2"), "50:text/plain:*.txt\n").expect("written");
    let note = root.join("note");
    // For a tab it greets the host first, as the toolkit's lines begin: who never does has nothing to lose,
    // and isn't asked before it is closed. Then it says nothing more, and ends with "note.shows".
    let script = "#!/bin/sh\n\
                  [ \"$1\" = --embedded ] && printf \"paranoid-guest\\001\\000$(cat \"$0.knows\")\" >&0\n\
                  printf '%s\\n' \"$DESKTOP_STARTUP_ID\" \"$@\" > \"$0.new\"\n\
                  mv \"$0.new\" \"$0.ran\"\n\
                  [ -f \"$1\" ] && exec 3< \"$1\"\n\
                  while [ \"$1\" = --embedded ] && [ -e \"$0.shows\" ]; do sleep 0.02; done\n\
                  while [ -e \"$0.stays\" ]; do sleep 0.02; done\n";
    fs::write(&note, script).expect("written");
    fs::set_permissions(&note, PermissionsExt::from_mode(0o755)).expect("ours");
    let app =
        format!("[Desktop Entry]\nType=Application\nName=Viewer\nExec={} %F\n", note.display());
    fs::write(share.join("applications/viewer.desktop"), app).expect("written");
    let defaults = "[Default Applications]\ntext/plain=viewer.desktop\n";
    fs::write(root.join("home/.config/mimeapps.list"), defaults).expect("written");
    let config = config.replace("TERMINAL", &note.display().to_string());
    fs::write(root.join("home/.config/quoin/quoin.conf"), config).expect("written");
}

/// The way to another machine, whose home is the folder "there". It never answers before
/// [`Desk::answer`].
fn ssh(root: &Path) -> Ssh {
    fs::write(root.join("mode"), "hang").expect("written");
    let set =
        |name: &str, value: &str| OsString::from(format!("{name}={}/{value}", root.display()));
    let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fake-ssh");
    let command =
        vec!["env".into(), set("HOME", "there"), set("FAKE_SSH_MODE", "mode"), fake.into()];
    // Cargo puts it one folder above the tests. Every test of the whole workspace builds it.
    let tests = std::env::current_exe().expect("this test");
    let serve = tests.ancestors().nth(2).map(|folder| folder.join("quoin-serve"));
    let build = option_env!("GBK_VERSION").unwrap_or("unset").to_owned();
    Ssh { command, serve, build }
}

impl Desk {
    fn new(names: &[&str]) -> Self {
        Self::with_config(names, "")
    }

    fn with_config(names: &[&str], config: &str) -> Self {
        Self::with(names, config, false)
    }

    /// One where an application shows texts in tabs.
    fn with_editor(names: &[&str]) -> Self {
        Self::with(names, "", true)
    }

    fn with(names: &[&str], config: &str, has_editor: bool) -> Self {
        let number = MADE.fetch_add(1, Ordering::Relaxed);
        let name = format!("quoin-window-{}-{number}", std::process::id());
        let root = std::env::temp_dir().join(name);
        furnish(&root, config);
        make(&root.join("files"), names);
        let home = root.join("home").into_os_string();
        let get = |name: &str| match name {
            "HOME" => Some(home.clone()),
            // Nothing of the machine's own.
            "XDG_DATA_DIRS" => Some(OsString::from("/nowhere")),
            _ => None,
        };
        let folders = Folders::from_environment(&get).expect("a home");
        let (config, problems) = load_config(&folders);
        assert_eq!(problems, Vec::<String>::new());
        let types = Arc::new(load_types(&folders, &config));
        let program = Program::new(fonts(), CLASSIC).expect("a program");
        let proxy = Mutex::new(program.proxy());
        let tell = move || {
            let proxy: &Proxy<Message> = &lock(&proxy);
            drop(proxy.send(Message::IconsReady));
        };
        let reader = AppReader { path: root.join("reader"), build: "one".to_owned() };
        let icons = Icons::new("hicolor", &folders, Arc::clone(&types), &reader, tell);
        let icons = icons.expect("a thread");
        let icons = Arc::new(icons);
        let ssh = ssh(&root);
        let proxy = Mutex::new(program.proxy());
        let machines = Machines::new(ssh, Times::default(), move |host, state| {
            let proxy: &Proxy<Message> = &lock(&proxy);
            drop(proxy.send(Message::Machine(host.clone(), state.clone())));
        });
        let machines = Arc::new(machines);
        let started = Instant::now();
        let clock = Clock::new(move || started.elapsed());
        let underway = Underway::default();
        let jobs = underway.clone();
        // It greets and says nothing more: what one would say, `Desk::embedded` does.
        let application = Application::new("Editor", root.join("note")).argument("--embedded");
        let media = vec!["text/plain".to_owned()];
        let editor = EmbedApp {
            id: "org.example.Editor".to_owned(),
            application,
            media,
            reads_locked_in: false,
        };
        let applications = has_editor.then_some(editor).into_iter().collect();
        make(&root, &["note.shows"]);
        // What it says it knows of what was added to the lines since the first version: how to move, which is 2.
        fs::write(root.join("note.knows"), "\\002\\000").expect("written");
        let all = Rc::new(RefCell::new(AllInstalled { applications, refused: Vec::new() }));
        let here = Rc::clone(&all);
        let installed = Installed::new(move || here.borrow().clone());
        let setup =
            Setup { folders, config, types, icons, machines, clock, underway: jobs, installed };
        let canvas = Canvas::new(SIZE).expect("a canvas");
        Self {
            root,
            program,
            quoin: Quoin::new(setup),
            canvas,
            underway,
            orders: Vec::new(),
            clipboard: Offer::new(),
            installed: all,
        }
    }

    fn files(&self) -> PathBuf {
        self.root.join("files")
    }

    fn place(&self, name: &str) -> Place {
        Place::here(&self.files()).and_then(|here| here.join(Path::new(name))).expect("a place")
    }

    /// Opens a window on `name` in the folder "files", and waits until it is read.
    fn open(&mut self, name: &str) -> WindowId {
        let place = self.place(name);
        self.quoin.open(&mut self.program, &place, Vec::new()).expect("a window");
        let id = *self.program.windows().last().expect("a window");
        self.wait_at(id, &place);
        id
    }

    fn seen(&self, id: WindowId) -> Seen {
        self.quoin.seen(id).expect("an open window")
    }

    fn step(&mut self) {
        self.program.take_inbox(&mut self.quoin).expect("no error");
        for id in self.program.windows() {
            let ui = self.program.window(id).expect("open");
            ui.layout(SIZE);
            ui.paint(&mut self.canvas);
        }
        self.program.settle(&mut self.quoin, None).expect("no error");
        self.obey();
    }

    /// Is the clipboard, and keeps every other order.
    fn obey(&mut self) {
        loop {
            let orders = self.program.take_orders();
            if orders.is_empty() {
                return;
            }
            for order in orders {
                match order {
                    Order::Clipboard(_, ClipboardAsk::Offer(Selection::Clipboard, offer)) => {
                        self.clipboard = offer;
                    }
                    Order::Clipboard(id, ClipboardAsk::Read(number, _, want)) => {
                        let got = self.got(&want);
                        let answered =
                            self.program.clipboard_answer(&mut self.quoin, id, number, got);
                        answered.expect("no error");
                    }
                    order @ (Order::Open(..)
                    | Order::Close(_)
                    | Order::Orphan(_)
                    | Order::Raise(..)
                    | Order::Attention(_)
                    | Order::Clipboard(..)
                    | Order::Drag(..)
                    | Order::Give(..)
                    | Order::Launch(..)
                    | Order::NotLaunched(_)
                    | Order::Appeared(_)
                    | Order::Serve(..)
                    | Order::Refuse(..)
                    | Order::Tell(..)
                    | Order::Tray(_)
                    | Order::OpenOther(..)) => self.orders.push(order),
                }
            }
        }
    }

    fn got(&self, want: &Want) -> Got {
        let formats: Vec<String> = self.clipboard.formats().map(str::to_owned).collect();
        match want {
            Want::Formats if formats.is_empty() => Got::Nothing,
            Want::Formats => Got::Formats(formats),
            Want::FirstOf(wanted) => {
                let first = wanted.iter().find(|format| formats.contains(format));
                let data = first.and_then(|format| {
                    let bytes = self.clipboard.make(format)?;
                    Some(Got::Data { format: format.clone(), bytes })
                });
                data.unwrap_or(Got::Nothing)
            }
        }
    }

    /// The window with this title that was opened last, once there is one.
    #[track_caller]
    fn dialog(&mut self, title: &str) -> WindowId {
        let mut found = None;
        self.wait(title, |desk| {
            let mut opened = desk.orders.iter().filter_map(|order| {
                if let Order::Open(id, opening) = order {
                    (opening.title == title).then_some(*id)
                } else {
                    None
                }
            });
            found = opened.rfind(|&id| desk.program.is_open(id));
            found.is_some()
        });
        found.expect("it was waited for")
    }

    /// Presses the button with this letter, as Alt and the letter do.
    fn press(&mut self, dialog: WindowId, letter: char) {
        self.key(dialog, Key::Char(letter), ALT);
    }

    /// Types into the field that has the keyboard, instead of all that is in it.
    fn retype(&mut self, id: WindowId, text: &str) {
        self.key(id, Key::Char('a'), CTRL);
        self.letters(id, text);
    }

    #[track_caller]
    fn wait_selected(&mut self, id: WindowId, names: &[&str]) {
        self.wait(&format!("{names:?} selected"), |desk| desk.selected(id) == names);
    }

    #[track_caller]
    fn wait_for_jobs(&mut self) {
        self.wait("the jobs end", |desk| desk.underway.count() == 0);
        // What they said last.
        self.step();
    }

    /// Selects one item, by the mouse.
    fn select(&mut self, id: WindowId, name: &str) {
        let at = self.at(id, name);
        self.click(id, at, MouseButton::Left);
        // The next click there is not a double one.
        self.key(id, Key::Escape, PLAIN);
        assert_eq!(self.selected(id), [name]);
    }

    /// Keeps a picture of what was drawn last, if somebody wants to look at it.
    fn keep(&self, name: &str) {
        if let Some(folder) = std::env::var_os("QUOIN_PICTURES") {
            let file = Path::new(&folder).join(format!("{name}.ppm"));
            fs::write(file, self.canvas.to_ppm()).expect("written");
        }
    }

    fn text_of(&self, name: &str) -> String {
        fs::read_to_string(self.files().join(name)).expect("a file")
    }

    fn has(&self, name: &str) -> bool {
        self.files().join(name).exists()
    }

    fn path(&mut self, id: WindowId) -> String {
        let path = self.seen(id).path;
        self.program.window(id).expect("open").view(path).expect("a view").labels().join("|")
    }

    /// The middle of a button of the path, in the window.
    fn path_at(&mut self, id: WindowId, label: &str) -> Point {
        let path = self.seen(id).path;
        let ui = self.program.window(id).expect("open");
        let whole = ui.rect(path).expect("a view");
        let part = ui.view(path).expect("a view").place_of(label).expect("a button");
        let part: Rect = part.moved(whole.x(), whole.y());
        Point::new(part.center(1), part.middle(1))
    }

    /// What the windows say, the files in them, and those that are selected.
    fn shown(&mut self) -> Vec<(String, Vec<String>, Vec<String>)> {
        let ids: Vec<_> = self
            .program
            .windows()
            .into_iter()
            .filter(|&id| self.quoin.seen(id).is_some())
            .collect();
        ids.into_iter()
            .map(|id| (self.seen(id).status, self.names(id), self.selected(id)))
            .collect()
    }

    #[track_caller]
    fn wait(&mut self, what: &str, mut is_so: impl FnMut(&mut Self) -> bool) {
        let start = Instant::now();
        loop {
            self.step();
            if is_so(self) {
                return;
            }
            let is_late = start.elapsed() >= PATIENCE;
            assert!(!is_late, "waited in vain: {what}; the windows show {:#?}", self.shown());
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Until this folder is shown, and read.
    #[track_caller]
    fn wait_at(&mut self, id: WindowId, place: &Place) {
        self.wait(&place.to_string(), |desk| {
            let seen = desk.seen(id);
            seen.place == *place && seen.status.ends_with(" free")
        });
    }

    #[track_caller]
    fn wait_status(&mut self, id: WindowId, start: &str) {
        self.wait(start, |desk| desk.seen(id).status.starts_with(start));
    }

    fn event(&mut self, id: WindowId, event: Event) {
        self.program.event(&mut self.quoin, id, event, None).expect("no error");
        self.step();
    }

    fn key(&mut self, id: WindowId, key: Key, held: Modifiers) {
        self.event(id, Event::Key(key, held));
    }

    fn letters(&mut self, id: WindowId, text: &str) {
        for letter in text.chars() {
            self.key(id, Key::Char(letter), PLAIN);
        }
    }

    /// What the file view shows, from left to right and down.
    fn items<T>(&mut self, id: WindowId, of: impl Fn(&Item<'_>) -> T) -> Vec<T> {
        let files = self.seen(id).files;
        let view = self.program.window(id).expect("open").view(files).expect("a view").view();
        let whole = view::Place { x: 0, y: 0, width: i32::MAX, height: i32::MAX };
        view.items(whole).map(|item| of(&item)).collect()
    }

    fn names(&mut self, id: WindowId) -> Vec<String> {
        self.items(id, |item| item.row.shown().into_owned())
    }

    fn selected(&mut self, id: WindowId) -> Vec<String> {
        let all = self.items(id, |item| (item.is_selected, item.row.shown().into_owned()));
        all.into_iter().filter(|(is_selected, _)| *is_selected).map(|(_, name)| name).collect()
    }

    /// The middle of an item, in the window.
    fn at(&mut self, id: WindowId, name: &str) -> Point {
        let files = self.seen(id).files;
        let rect = self.program.window(id).expect("open").rect(files).expect("a view");
        let middle = |item: &Item<'_>| {
            let place = item.place;
            let x = rect.x().saturating_add(place.x).saturating_add(place.width / 2);
            let y = rect.y().saturating_add(place.y).saturating_add(place.height / 2);
            (item.row.shown() == name).then(|| Point::new(x, y))
        };
        self.items(id, middle).into_iter().flatten().next().expect("an item in sight")
    }

    /// What the status line has room for, a text for each line or part.
    fn status_lines(&mut self, id: WindowId) -> Vec<String> {
        self.step();
        let line = self.seen(id).status_line;
        let ui = self.program.window(id).expect("open");
        ui.view(line).expect("a view").lines().into_iter().map(str::to_owned).collect()
    }

    /// Lets time pass for the windows.
    fn wait_out(&mut self, time: Duration) {
        self.program.advance(&mut self.quoin, time).expect("no error");
        self.step();
    }

    fn click(&mut self, id: WindowId, at: Point, button: MouseButton) {
        self.event(id, Event::Pressed(at, button, PLAIN, 0));
        self.event(id, Event::Released(at, button));
    }

    /// Goes down in the open menu to its nth item that can be chosen, and chooses it.
    fn choose(&mut self, id: WindowId, number: usize) {
        for _ in 0..number {
            self.key(id, Key::Down, PLAIN);
        }
        self.key(id, Key::Enter, PLAIN);
    }

    fn has_menu(&mut self, id: WindowId) -> bool {
        self.program.window(id).expect("open").popups().iter().any(|popup| !popup.is_tip)
    }

    /// What was offered to the clipboard last.
    fn offered(&mut self) -> Offer {
        self.obey();
        std::mem::take(&mut self.clipboard)
    }

    /// Gives a token to the application that waits for one, and says what it was started with.
    fn launched(&mut self) -> Vec<String> {
        self.obey();
        let mut orders = std::mem::take(&mut self.orders).into_iter();
        let number =
            orders.find_map(
                |order| {
                    if let Order::Launch(number, _) = order { Some(number) } else { None }
                },
            );
        let number = number.expect("a launch");
        self.program.launched(&mut self.quoin, number, "token-1".to_owned()).expect("no error");
        let ran = self.root.join("note.ran");
        self.wait("the application runs", |_| ran.exists());
        let text = fs::read_to_string(&ran).expect("its note");
        fs::remove_file(ran).expect("ours");
        text.lines().map(str::to_owned).collect()
    }

    fn text(offer: &Offer, format: &str) -> String {
        String::from_utf8(offer.make(format).expect("the format")).expect("text")
    }
}

#[test]
fn it_goes_in_and_out_of_folders() {
    let mut desk = Desk::new(&["a/", "b/", "sub/", "sub/x", "sub/y", ".hid", "f.txt"]);
    let (root, sub) = (desk.place("."), desk.place("sub"));
    let id = desk.open(".");
    assert_eq!(desk.names(id), ["a", "b", "sub", "f.txt"]);
    assert!(desk.seen(id).status.starts_with("3 folders · 1 file   "), "{:?}", desk.seen(id));
    desk.letters(id, "s");
    assert_eq!(desk.seen(id).status, "Find: s");
    desk.key(id, Key::Escape, PLAIN);
    assert_eq!(desk.selected(id), ["sub"]);
    assert!(desk.seen(id).status.starts_with("sub   "), "{:?}", desk.seen(id));
    desk.key(id, Key::Down, PLAIN);
    assert!(desk.seen(id).status.starts_with("f.txt  5 bytes   "), "{:?}", desk.seen(id));
    desk.key(id, Key::Char('a'), CTRL);
    assert!(desk.seen(id).status.starts_with("4 selected  5 bytes   "), "{:?}", desk.seen(id));

    let at = desk.at(id, "sub");
    desk.click(id, at, MouseButton::Left);
    desk.click(id, at, MouseButton::Left);
    desk.wait_at(id, &sub);
    assert!(desk.seen(id).status.starts_with("2 files"), "{:?}", desk.seen(id));

    desk.key(id, Key::Up, ALT);
    desk.wait_at(id, &root);
    assert_eq!(desk.selected(id), ["sub"], "where we were is where we are");
    desk.key(id, Key::Left, ALT);
    desk.wait_at(id, &sub);
    desk.event(id, Event::Pressed(at, MouseButton::Forward, PLAIN, 0));
    desk.wait_at(id, &root);
    desk.key(id, Key::Right, ALT);
    desk.wait_at(id, &root);
    desk.event(id, Event::Pressed(at, MouseButton::Back, PLAIN, 0));
    desk.wait_at(id, &sub);
    desk.key(id, Key::Home, ALT);
    let home = Place::here(&desk.root.join("home")).expect("a place");
    desk.wait_at(id, &home);
}

#[test]
fn a_folder_that_goes_leaves_the_nearest_one_that_is_there() {
    let mut desk = Desk::new(&["keep/", "doomed/deeper/"]);
    let root = desk.place(".");
    let id = desk.open("doomed/deeper");
    fs::remove_dir_all(desk.files().join("doomed")).expect("ours");
    desk.wait_at(id, &root);
    let nowhere = desk.place("no/such/folder");
    desk.quoin.open(&mut desk.program, &nowhere, Vec::new()).expect("a window");
    let second = *desk.program.windows().last().expect("a window");
    desk.wait_at(second, &root);
    assert_eq!(desk.names(second), ["keep"]);
}

#[test]
fn news_of_a_folder_that_was_left_is_not_heard() {
    let mut desk = Desk::new(&["sub/", "sub/x"]);
    let id = desk.open("sub");
    let proxy = desk.program.proxy();
    let gone = |visit| Message::News { window: id, visit, news: News::Rows(Update::Gone) };
    proxy.send(gone(0)).expect("a program");
    desk.step();
    assert_eq!(desk.seen(id).place, desk.place("sub"));
    // The same of the one that is shown.
    proxy.send(gone(1)).expect("a program");
    desk.step();
    assert_eq!(desk.seen(id).place, desk.place("."));
}

#[test]
fn hidden_files_the_order_and_the_view_change() {
    let mut desk = Desk::new(&["sub/", ".hid", "b.txt", "a.txt"]);
    fs::write(desk.files().join("b.txt"), "longer than the other").expect("written");
    let id = desk.open(".");
    desk.key(id, Key::Char('h'), CTRL);
    assert_eq!(desk.names(id), ["sub", ".hid", "a.txt", "b.txt"]);
    // Caps Lock.
    desk.key(id, Key::Char('H'), CTRL);
    assert_eq!(desk.names(id), ["sub", "a.txt", "b.txt"]);
    let compact = desk.items(id, |item| item.place);
    desk.key(id, Key::Char('1'), CTRL);
    assert_ne!(desk.items(id, |item| item.place), compact, "Icons");
    // It is remembered, by the next window too.
    let second = desk.open(".");
    assert_eq!(desk.items(second, |item| item.place), desk.items(id, |item| item.place));
    let views = desk.root.join("home/.local/state/quoin/views.ini");
    assert!(fs::read_to_string(views).expect("written").contains("icons"));
    desk.key(id, Key::Char('3'), CTRL);
    assert_eq!(desk.items(id, |item| item.place), compact);
}

#[test]
fn what_changes_in_the_folder_shows() {
    let mut desk = Desk::new(&["a.txt"]);
    let id = desk.open(".");
    make(&desk.files(), &["b.txt"]);
    desk.wait_status(id, "2 files");
    fs::remove_file(desk.files().join("a.txt")).expect("ours");
    desk.wait_status(id, "1 file ");
    assert_eq!(desk.names(id), ["b.txt"]);
}

#[test]
fn a_menu_is_about_what_is_under_the_pointer() {
    let mut desk = Desk::new(&["a.txt", "b.txt", "sub/"]);
    let id = desk.open(".");
    let at = desk.at(id, "b.txt");
    desk.click(id, at, MouseButton::Right);
    assert!(desk.has_menu(id));
    assert_eq!(desk.selected(id), ["b.txt"]);
    // "Open With Viewer".
    desk.choose(id, 1);
    assert!(!desk.has_menu(id));
    let path = desk.files().join("b.txt").display().to_string();
    assert_eq!(desk.launched(), ["token-1".to_owned(), path]);
    // By the keyboard, on a folder.
    let at = desk.at(id, "sub");
    desk.click(id, at, MouseButton::Left);
    desk.key(id, Key::Menu, PLAIN);
    assert!(desk.has_menu(id));
    desk.choose(id, 1);
    let sub = desk.place("sub");
    desk.wait_at(id, &sub);
}

#[test]
fn opening_gives_an_application_all_its_files_at_once() {
    let mut desk = Desk::new(&["a.txt", "b.txt", "one/", "two/"]);
    let id = desk.open(".");
    desk.key(id, Key::Char('a'), CTRL);
    desk.key(id, Key::Enter, PLAIN);
    let started = desk.launched();
    let path = |name: &str| desk.files().join(name).display().to_string();
    assert_eq!(started, ["token-1".to_owned(), path("a.txt"), path("b.txt")]);
    // The folders have tabs of their own, and this one stays in front.
    let seen = desk.seen(id);
    assert_eq!(seen.tabs, [desk.place("."), desk.place("two"), desk.place("one")]);
    assert_eq!(seen.active, 0);
}

#[test]
fn a_file_that_nothing_opens_asks_for_an_application() {
    let mut desk = Desk::new(&["what.unknown", "a.txt"]);
    let id = desk.open(".");
    desk.select(id, "what.unknown");
    // Cancelled, nothing starts.
    desk.key(id, Key::Enter, PLAIN);
    let dialog = desk.dialog("Open With");
    desk.press(dialog, 'c');
    assert!(!desk.program.is_open(dialog));
    assert!(!desk.orders.iter().any(|order| matches!(order, Order::Launch(..))));
    // Chosen for always, it is what opens it from then on.
    desk.key(id, Key::Enter, PLAIN);
    let dialog = desk.dialog("Open With");
    desk.keep("choosing");
    desk.press(dialog, 'a');
    desk.press(dialog, 'o');
    let path = desk.files().join("what.unknown").display().to_string();
    assert_eq!(desk.launched(), ["token-1".to_owned(), path.clone()]);
    assert!(!desk.program.is_open(dialog));
    desk.key(id, Key::Enter, PLAIN);
    assert_eq!(desk.launched(), ["token-1".to_owned(), path]);
    let list = fs::read_to_string(desk.root.join("home/.config/mimeapps.list")).expect("a file");
    assert!(list.contains("viewer.desktop"), "{list}");
}

#[test]
fn another_application_once_is_not_for_always() {
    let mut desk = Desk::new(&["a.txt"]);
    let note = desk.root.join("note").display().to_string();
    let app = format!("[Desktop Entry]\nType=Application\nName=Editor\nExec={note} edit %F\n");
    let apps = desk.root.join("home/.local/share/applications");
    fs::write(apps.join("editor.desktop"), app).expect("written");
    let id = desk.open(".");
    desk.select(id, "a.txt");
    desk.key(id, Key::Menu, PLAIN);
    // Into "Open With", whose last item asks for another one.
    desk.key(id, Key::Down, PLAIN);
    desk.key(id, Key::Down, PLAIN);
    desk.key(id, Key::Right, PLAIN);
    desk.key(id, Key::End, PLAIN);
    desk.key(id, Key::Enter, PLAIN);
    let dialog = desk.dialog("Open With");
    // The one that opens it now comes first, then the rest.
    desk.key(dialog, Key::Down, PLAIN);
    desk.key(dialog, Key::Enter, PLAIN);
    let path = desk.files().join("a.txt").display().to_string();
    assert_eq!(desk.launched(), ["token-1", "edit", &path]);
    desk.key(id, Key::Enter, PLAIN);
    assert_eq!(desk.launched(), ["token-1", &path]);
}

fn field(desk: &Desk, id: WindowId, label: &str) -> Option<String> {
    let seen = desk.quoin.seen_properties(id)?;
    seen.fields.into_iter().find(|(name, _)| *name == label).map(|(_, value)| value)
}

#[test]
fn properties_say_what_a_file_is_and_who_may_use_it() {
    let mut desk = Desk::new(&["notes.txt", "sub/"]);
    let notes = desk.files().join("notes.txt");
    let mode = |mode| fs::set_permissions(&notes, PermissionsExt::from_mode(mode));
    // Setuid is not theirs to change, and stays.
    mode(0o4640).expect("ours");
    let id = desk.open(".");
    desk.select(id, "notes.txt");
    desk.key(id, Key::Enter, ALT);
    let window = desk.dialog("notes.txt Properties");
    desk.wait("it is read", |desk| field(desk, window, "Name").is_some());
    desk.keep("properties");
    assert_eq!(field(&desk, window, "Name").as_deref(), Some("notes.txt"));
    assert_eq!(field(&desk, window, "Location"), Some(desk.files().display().to_string()));
    assert_eq!(field(&desk, window, "Size").as_deref(), Some("5 bytes (5 bytes)"));
    assert!(field(&desk, window, "Owner").is_some_and(|owner| owner.ends_with(')')), "a name");
    let octal = |desk: &Desk| desk.quoin.seen_properties(window).expect("open").octal;
    assert_eq!(octal(&desk).as_deref(), Some("640"));
    // Nothing to apply yet.
    desk.press(window, 'a');
    assert_eq!(desk.underway.count(), 0);
    // The owner may run it, and others may read it.
    for number in [2, 6] {
        let toggle = desk.quoin.seen_properties(window).expect("open").toggles[number];
        let rect = desk.program.window(window).expect("open").rect(toggle).expect("a box");
        desk.click(window, Point::new(rect.center(1), rect.middle(1)), MouseButton::Left);
    }
    assert_eq!(octal(&desk).as_deref(), Some("744"));
    let now = || fs::metadata(&notes).expect("a file").permissions().mode() & 0o7777;
    assert_eq!(now(), 0o4640, "nothing changes before it is applied");
    desk.press(window, 'a');
    desk.wait("it is applied", |_| now() == 0o4744);
    // It is read again: there is nothing more to apply.
    desk.wait("it is read again", |desk| {
        desk.quoin.seen_properties(window).is_some_and(|seen| !seen.can_apply && seen.asked == 2)
    });
    desk.key(window, Key::Escape, PLAIN);
    assert!(!desk.program.is_open(window));

    // Without a selection it is about the folder, which has no size.
    desk.key(id, Key::Escape, PLAIN);
    desk.key(id, Key::Up, ALT);
    let root = Place::here(&desk.root).expect("a place");
    desk.wait_at(id, &root);
    desk.key(id, Key::Left, ALT);
    let files = desk.place(".");
    desk.wait_at(id, &files);
    desk.key(id, Key::Char('a'), CTRL);
    desk.key(id, Key::Enter, ALT);
    assert_eq!(desk.seen(id).status, "Properties: select one item");
}

#[test]
fn properties_of_the_folder_close_with_its_window() {
    let mut desk = Desk::new(&[]);
    let id = desk.open(".");
    desk.key(id, Key::Enter, ALT);
    let window = desk.dialog("files Properties");
    desk.wait("it is read", |desk| field(desk, window, "Type").is_some());
    assert_eq!(field(&desk, window, "Type").as_deref(), Some("Folder"));
    assert_eq!(field(&desk, window, "Size"), None);
    desk.key(id, Key::Char('q'), CTRL);
    desk.step();
    assert_eq!(desk.program.windows(), []);
}

#[test]
fn properties_of_what_is_gone_say_so() {
    let mut desk = Desk::new(&["a.txt"]);
    let id = desk.open(".");
    desk.select(id, "a.txt");
    fs::remove_file(desk.files().join("a.txt")).expect("ours");
    // The window hasn't heard of it yet.
    desk.program.event(&mut desk.quoin, id, Event::Key(Key::Enter, ALT), None).expect("no error");
    desk.obey();
    let window = desk.dialog("a.txt Properties");
    desk.wait("the reason", |desk| {
        let seen = desk.quoin.seen_properties(window).expect("open");
        seen.status.starts_with("Can't read details: ")
    });
}

#[test]
fn a_missing_terminal_is_said() {
    let config = "[General]\nTerminal=/no/such/terminal\n";
    let mut desk = Desk::with_config(&[], config);
    let id = desk.open(".");
    desk.key(id, Key::F(4), PLAIN);
    assert!(desk.seen(id).status.starts_with("Terminal: "), "{:?}", desk.seen(id));
}

#[test]
fn copied_files_can_be_had_in_every_way() {
    let mut desk = Desk::new(&["a b.txt", "c.txt"]);
    let id = desk.open(".");
    desk.key(id, Key::Char('a'), CTRL);
    desk.key(id, Key::Char('x'), CTRL);
    assert_eq!(desk.seen(id).status, "2 items cut");
    let offer = desk.offered();
    let folder = desk.files().display().to_string();
    let gnome = format!("cut\nfile://{folder}/a%20b.txt\nfile://{folder}/c.txt");
    assert_eq!(Desk::text(&offer, "x-special/gnome-copied-files"), gnome);
    let uris = format!("file://{folder}/a%20b.txt\r\nfile://{folder}/c.txt\r\n");
    assert_eq!(Desk::text(&offer, "text/uri-list"), uris);
    let text = Desk::text(&offer, paranoid_ui::TEXT);
    assert_eq!(text, format!("{folder}/a b.txt\n{folder}/c.txt"));
    assert!(offer.formats().any(|format| format == "x-special/quoin-locations"));
    desk.key(id, Key::Char('c'), CTRL);
    assert_eq!(desk.seen(id).status, "2 items copied");
}

#[test]
fn windows_open_and_close() {
    let mut desk = Desk::new(&["a.txt"]);
    let id = desk.open(".");
    desk.key(id, Key::Char('n'), CTRL);
    let windows = desk.program.windows();
    let [_, second] = windows.as_slice() else { panic!("{windows:?}") };
    let place = desk.place(".");
    desk.wait_at(*second, &place);
    desk.key(id, Key::Char('w'), CTRL);
    desk.step();
    assert_eq!(desk.program.windows(), [*second]);
    desk.key(*second, Key::Char('q'), CTRL);
    assert_eq!(desk.program.windows().len(), 0);
}

#[test]
fn names_that_were_asked_for_are_selected() {
    let mut desk = Desk::new(&["a.txt", "b.txt", ".c"]);
    let place = desk.place(".");
    let names = vec![OsString::from("b.txt"), OsString::from(".c")];
    desk.quoin.open(&mut desk.program, &place, names).expect("a window");
    let id = *desk.program.windows().last().expect("a window");
    desk.wait_status(id, "2 selected");
    assert_eq!(desk.selected(id), [".c", "b.txt"], "a hidden one is shown for it");
}

#[test]
fn icons_follow_the_desktops_theme() {
    let mut desk = Desk::new(&["sub/"]);
    let other = desk.root.join("home/.local/share/icons/Other");
    fs::create_dir_all(other.join("48")).expect("a folder");
    let theme = "[Icon Theme]\nName=Other\nDirectories=48\n[48]\nSize=48\nType=Fixed\n";
    fs::write(other.join("index.theme"), theme).expect("written");
    // There, a folder looks like a page.
    let page = include_bytes!("icons/page.png");
    fs::write(other.join("48/inode-directory.png"), page).expect("written");
    desk.quoin.follow_desktop(&mut desk.program);
    let id = desk.open(".");
    desk.key(id, Key::Char('1'), CTRL);
    desk.wait("a folder", |desk| folder_pixels(desk) >= 1400);
    let settings = Desktop { icon_theme: Some("Other".to_owned()), ..Desktop::default() };
    desk.program.set_desktop(&settings);
    desk.wait("another theme's", |desk| folder_pixels(desk) == 0);
    // Not only gone: the page's white is there.
    desk.wait("a page", |desk| {
        let (pixels, _) = desk.canvas.rows(paranoid_ui::Rect::of(SIZE)).as_chunks::<4>();
        pixels.iter().filter(|pixel| matches!(pixel, [250, 250, 250, _])).count() >= 1100
    });
}

/// How much is drawn in the colour of the test's folder icon.
fn folder_pixels(desk: &Desk) -> usize {
    let (pixels, _) = desk.canvas.rows(paranoid_ui::Rect::of(SIZE)).as_chunks::<4>();
    let is_it = |pixel: &&[u8; 4]| matches!(pixel, [40, 170, 230, _] | [230, 170, 40, _]);
    pixels.iter().filter(is_it).count()
}

/// With `QUOIN_PICTURES` set to a folder, the pictures are kept there to be looked at.
#[test]
fn icons_and_names_are_drawn() {
    let names = ["sub/", "a.txt", "b.txt", "A name that is much too long for its two lines.txt"];
    let mut desk = Desk::new(&names);
    let id = desk.open(".");
    for (key, name, least) in [('3', "compact", 80), ('1', "icons", 1400)] {
        desk.key(id, Key::Char(key), CTRL);
        desk.key(id, Key::Down, PLAIN);
        desk.wait("the icons", |desk| folder_pixels(desk) >= least);
        desk.keep(name);
    }
}

/// An answer of the program that reads them, with an icon of one colour.
fn app_answer(name: &str, side: u32, color: u32) -> Vec<u8> {
    let mut answer = b"QUOIN-APPIMAGE 1\n".to_vec();
    for text in [name, "1.2"] {
        answer.extend(u32::try_from(text.len()).expect("short").to_le_bytes());
        answer.extend(text.bytes());
    }
    answer.extend([side.to_le_bytes(), side.to_le_bytes()].concat());
    answer.extend((0..side.saturating_mul(side)).flat_map(|_| color.to_le_bytes()));
    answer
}

#[test]
fn app_images_have_icons_of_their_own() {
    let mut desk = Desk::new(&["Tool.AppImage", "z/"]);
    let script = "#!/bin/sh\necho >> \"$0.runs\"\ncat \"$1\"\n";
    let reader = desk.root.join("reader");
    fs::write(&reader, script).expect("written");
    fs::set_permissions(&reader, PermissionsExt::from_mode(0o755)).expect("ours");
    let app = desk.files().join("Tool.AppImage");
    let count = |desk: &Desk, color: [u8; 3]| {
        let (pixels, _) = desk.canvas.rows(paranoid_ui::Rect::of(SIZE)).as_chunks::<4>();
        let [red, green, blue] = color;
        let is_it = |pixel: &&[u8; 4]| {
            let [a, b, c, _] = **pixel;
            (a, b, c) == (red, green, blue) || (a, b, c) == (blue, green, red)
        };
        pixels.iter().filter(is_it).count()
    };
    fs::write(&app, app_answer("Tool", 48, 0xFF11_CC22)).expect("written");
    let id = desk.open(".");
    // Compact has no room for them, and nobody is asked.
    desk.key(id, Key::Char('3'), CTRL);
    desk.wait("the usual icon", |desk| folder_pixels(desk) >= 80);
    assert_eq!(count(&desk, [0x11, 0xCC, 0x22]), 0);
    assert!(!desk.root.join("reader.runs").exists(), "asked for nothing");
    desk.key(id, Key::Char('1'), CTRL);
    desk.wait("its icon", |desk| count(desk, [0x11, 0xCC, 0x22]) >= 2000);
    desk.keep("app-image");
    // Another file under that name is another application.
    fs::write(desk.root.join("new"), app_answer("Other tool", 48, 0xFFCC_1144)).expect("written");
    fs::rename(desk.root.join("new"), &app).expect("renamed");
    desk.wait("the new icon", |desk| count(desk, [0xCC, 0x11, 0x44]) >= 2000);
    assert_eq!(count(&desk, [0x11, 0xCC, 0x22]), 0);
    // Its name is shown: with another of that length, nothing else differs.
    let picture = |desk: &Desk| desk.canvas.rows(paranoid_ui::Rect::of(SIZE)).to_vec();
    let before = picture(&desk);
    fs::write(desk.root.join("new"), app_answer("Third tool", 48, 0xFFCC_1144)).expect("written");
    fs::rename(desk.root.join("new"), &app).expect("renamed");
    desk.wait("the new name", |desk| {
        picture(desk) != before && count(desk, [0xCC, 0x11, 0x44]) >= 2000
    });
}

#[test]
fn tabs_open_move_and_close() {
    let mut desk = Desk::new(&["one/", "two/", "three/", ".hidden"]);
    let (root, one) = (desk.place("."), desk.place("one"));
    let id = desk.open(".");
    desk.key(id, Key::Char('t'), CTRL);
    desk.wait_at(id, &root);
    assert_eq!((desk.seen(id).tabs.len(), desk.seen(id).active), (2, 1));
    // Where one tab goes, the other doesn't.
    desk.select(id, "one");
    desk.key(id, Key::Enter, PLAIN);
    desk.wait_at(id, &one);
    desk.key(id, Key::PageUp, CTRL);
    desk.wait_at(id, &root);
    assert!(!desk.path(id).contains("one"), "the path is that of the tab: {}", desk.path(id));
    assert_eq!(desk.seen(id).tabs, [root.clone(), one.clone()]);
    // No further than the ends.
    desk.key(id, Key::PageUp, CTRL);
    assert_eq!(desk.seen(id).active, 0);
    // Hidden files show in all of them.
    desk.key(id, Key::PageDown, CTRL);
    desk.key(id, Key::Up, ALT);
    desk.wait_at(id, &root);
    desk.key(id, Key::Char('h'), CTRL);
    desk.key(id, Key::PageUp, CTRL);
    assert_eq!(desk.names(id), ["one", "three", "two", ".hidden"]);
    // A new tab is beside the one that it was opened from.
    desk.select(id, "one");
    desk.key(id, Key::Char('t'), CTRL);
    assert_eq!((desk.seen(id).tabs.len(), desk.seen(id).active), (3, 1));
    // The last one takes the window with it.
    for left in [2, 1] {
        desk.key(id, Key::Char('w'), CTRL);
        assert_eq!(desk.seen(id).tabs.len(), left);
    }
    desk.key(id, Key::Char('w'), CTRL);
    assert_eq!(desk.program.windows().len(), 0);
}

#[test]
fn closed_tabs_come_back_where_they_were() {
    let mut desk = Desk::new(&["one/", "two/"]);
    let (root, one, two) = (desk.place("."), desk.place("one"), desk.place("two"));
    let id = desk.open(".");
    desk.key(id, Key::Char('t'), CTRL_SHIFT);
    assert_eq!(desk.seen(id).tabs.len(), 1, "there is nothing to have back");
    for name in ["one", "two"] {
        desk.key(id, Key::Char('t'), CTRL);
        desk.step();
        if desk.seen(id).place != root {
            desk.key(id, Key::Up, ALT);
        }
        desk.wait_at(id, &root);
        desk.select(id, name);
        desk.key(id, Key::Enter, PLAIN);
        desk.wait_at(id, &desk.place(name));
    }
    assert_eq!(desk.seen(id).tabs, [root.clone(), one.clone(), two.clone()]);
    desk.key(id, Key::PageUp, CTRL);
    desk.key(id, Key::Char('w'), CTRL);
    assert_eq!(desk.seen(id).place, two, "the next one is shown");
    desk.key(id, Key::Char('t'), CTRL_SHIFT);
    desk.wait_at(id, &one);
    assert_eq!(desk.seen(id).tabs, [root.clone(), one, two]);
    // Where it had been came with it.
    desk.key(id, Key::Left, ALT);
    desk.wait_at(id, &root);
}

#[test]
fn the_path_leads_up_and_down_again() {
    let mut desk = Desk::new(&[]);
    make(&desk.root.join("home"), &["a/b/"]);
    let home = Place::here(&desk.root.join("home")).expect("a place");
    let (a, b) = (home.join("a".as_ref()).expect("one"), home.join("a/b".as_ref()).expect("one"));
    let id = desk.open("../home/a/b");
    assert_eq!(desk.path(id), "home|a|[b]");
    let at = desk.path_at(id, "a");
    desk.click(id, at, MouseButton::Left);
    desk.wait_at(id, &a);
    assert_eq!(desk.path(id), "home|[a]|b");
    // The keyboard is with the files: this selects one, and opens it.
    desk.letters(id, "b");
    desk.key(id, Key::Enter, PLAIN);
    desk.wait_at(id, &b);
    // Up to where home is itself only a folder.
    for _ in 0..3 {
        desk.key(id, Key::Up, ALT);
    }
    let above = Place::here(&desk.root).expect("a place");
    desk.wait_at(id, &above);
    assert!(desk.path(id).starts_with("File System|"), "{}", desk.path(id));
    assert!(desk.path(id).ends_with("]|home|a|b"), "{}", desk.path(id));

    // The menu of a button is about its folder.
    let at = desk.path_at(id, "a");
    desk.click(id, at, MouseButton::Right);
    assert!(desk.has_menu(id));
    // "Open in New Tab".
    desk.choose(id, 2);
    desk.wait_at(id, &a);
    assert_eq!(desk.seen(id).tabs.len(), 2);
}

#[test]
fn a_place_can_be_typed() {
    let mut desk = Desk::new(&["sub/", "sub/x", "precious.txt"]);
    make(&desk.root.join("home"), &["a/"]);
    let (root, sub) = (desk.place("."), desk.place("sub"));
    let id = desk.open(".");
    desk.key(id, Key::Char('l'), CTRL);
    desk.retype(id, "sub");
    desk.key(id, Key::Enter, PLAIN);
    desk.wait_at(id, &sub);
    desk.key(id, Key::Char('l'), CTRL);
    desk.retype(id, "~/a");
    desk.key(id, Key::Enter, PLAIN);
    let a = Place::here(&desk.root.join("home/a")).expect("a place");
    desk.wait_at(id, &a);
    // Escape stays here, and gives the keyboard back to the files.
    desk.key(id, Key::Char('l'), CTRL);
    desk.letters(id, "/nowhere");
    desk.key(id, Key::Escape, PLAIN);
    assert_eq!(desk.seen(id).place, a);
    desk.key(id, Key::Left, ALT);
    desk.key(id, Key::Left, ALT);
    desk.wait_at(id, &root);

    // Keys that are for the text never reach the files that are selected.
    desk.select(id, "precious.txt");
    desk.key(id, Key::Char('c'), CTRL);
    desk.key(id, Key::Char('l'), CTRL);
    desk.key(id, Key::Delete, PLAIN);
    desk.key(id, Key::Delete, PLAIN);
    desk.key(id, Key::Delete, SHIFT);
    desk.key(id, Key::F(2), PLAIN);
    desk.key(id, Key::Char('v'), CTRL);
    desk.key(id, Key::Char('w'), CTRL);
    assert_eq!(desk.underway.count(), 0);
    assert_eq!(desk.program.windows(), [id], "nothing was asked");
    // With the keyboard at the files again, the same key does it.
    desk.key(id, Key::Escape, PLAIN);
    desk.key(id, Key::Delete, PLAIN);
    desk.wait("it goes to the trash", |desk| !desk.has("precious.txt"));
    let trashed = desk.root.join("home/.local/share/Trash/files/precious.txt");
    desk.wait_for_jobs();
    assert!(trashed.exists());
}

#[test]
fn another_machines_home_is_waited_for() {
    let mut desk = Desk::new(&[]);
    let id = desk.open(".");
    let host = Host::new("ws").expect("a host");
    desk.key(id, Key::Char('l'), CTRL);
    desk.retype(id, "ws:docs");
    desk.key(id, Key::Enter, PLAIN);
    assert_eq!(desk.seen(id).status, "Connecting to ws…");
    let hello = proto::Hello {
        version: 1,
        build: "b".to_owned(),
        machine: String::new(),
        uid: 1,
        home: "/home/other".into(),
    };
    let ready = State::Ready(Arc::new(Met { hello, is_this_machine: false }));
    desk.program.proxy().send(Message::Machine(host.clone(), ready)).expect("a program");
    desk.step();
    let there = |path: &str| Place::there(&host, path.as_ref()).expect("a place");
    assert_eq!(desk.seen(id).place, there("/home/other/docs"));
    assert_eq!(desk.path(id), "ws: other|[docs]");
    // Home is that machine's.
    desk.key(id, Key::Home, ALT);
    assert_eq!(desk.seen(id).place, there("/home/other"));
    // And this is always the one here; Caps Lock makes no difference.
    let here = Place::here(&desk.root.join("home")).expect("a place");
    for letter in ['h', 'H'] {
        desk.key(id, Key::Char(letter), ALT);
        assert_eq!(desk.seen(id).place, here);
        desk.key(id, Key::Left, ALT);
        assert_eq!(desk.seen(id).place, there("/home/other"), "one can go back");
    }
}

#[test]
fn files_are_copied_moved_renamed_and_deleted() {
    let names = ["src/", "dst/", "src/a.txt", "src/b.txt", "dst/b.txt"];
    let mut desk = Desk::new(&names);
    fs::write(desk.files().join("src/b.txt"), "the new one").expect("written");
    let (src, dst) = (desk.place("src"), desk.place("dst"));
    let id = desk.open("src");
    desk.select(id, "a.txt");
    desk.key(id, Key::Char('c'), CTRL);
    desk.quoin.open(&mut desk.program, &dst, Vec::new()).expect("a window");
    let other = *desk.program.windows().last().expect("a window");
    desk.wait_at(other, &dst);
    desk.key(other, Key::Char('v'), CTRL);
    desk.wait_selected(other, &["a.txt"]);
    assert!(desk.has("src/a.txt") && desk.has("dst/a.txt"));
    desk.wait_for_jobs();

    // Cut, where there is one of that name already.
    desk.select(id, "b.txt");
    desk.key(id, Key::Char('x'), CTRL);
    desk.key(other, Key::Char('v'), CTRL);
    let question = desk.dialog("Moving");
    desk.press(question, 'k');
    desk.wait_selected(other, &["b (1).txt"]);
    desk.wait_for_jobs();
    assert_eq!(desk.text_of("dst/b (1).txt"), "the new one");
    assert_eq!(desk.text_of("dst/b.txt"), "hello");
    assert!(!desk.has("src/b.txt"));
    assert_eq!(desk.clipboard.formats().count(), 0, "it isn't there to be moved any more");
    assert_eq!(desk.seen(id).place, src);

    // The extension stays unless it is typed over.
    desk.select(other, "a.txt");
    desk.key(other, Key::F(2), PLAIN);
    let rename = desk.dialog("Rename");
    desk.letters(rename, "renamed");
    desk.key(rename, Key::Enter, PLAIN);
    desk.wait_selected(other, &["renamed.txt"]);
    desk.wait_for_jobs();
    // What isn't a name is said.
    desk.key(other, Key::F(2), PLAIN);
    let rename = desk.dialog("Rename");
    desk.retype(rename, "a/b");
    desk.key(rename, Key::Enter, PLAIN);
    let error = desk.dialog("Can't rename");
    desk.key(error, Key::Enter, PLAIN);
    assert!(!desk.program.is_open(error));

    // For good: only when told so.
    desk.key(other, Key::Delete, SHIFT);
    let delete = desk.dialog("Delete");
    desk.key(delete, Key::Enter, PLAIN);
    assert!(!desk.program.is_open(delete));
    assert_eq!(desk.underway.count(), 0, "Enter is for Cancel");
    desk.key(other, Key::Delete, SHIFT);
    let delete = desk.dialog("Delete");
    desk.press(delete, 'd');
    desk.wait("it is gone", |desk| !desk.has("dst/renamed.txt"));
    desk.wait_for_jobs();
    let trash = desk.root.join("home/.local/share/Trash/files/renamed.txt");
    assert!(!trash.exists());
}

#[test]
fn one_answer_can_be_for_all() {
    let names = ["src/", "dst/", "src/a", "src/b", "src/c", "dst/a", "dst/b", "dst/c"];
    let mut desk = Desk::new(&names);
    for name in ["src/a", "src/b", "src/c"] {
        fs::write(desk.files().join(name), "new").expect("written");
    }
    let id = desk.open("src");
    desk.key(id, Key::Char('a'), CTRL);
    desk.key(id, Key::Char('c'), CTRL);
    desk.key(id, Key::Up, ALT);
    desk.wait_at(id, &desk.place("."));
    desk.select(id, "dst");
    desk.key(id, Key::Enter, PLAIN);
    desk.wait_at(id, &desk.place("dst"));
    desk.key(id, Key::Char('v'), CTRL);
    // The first alone: Enter is for Skip.
    let first = desk.dialog("Copying");
    desk.key(first, Key::Enter, PLAIN);
    assert!(!desk.program.is_open(first));
    let mut second = first;
    desk.wait("the next question", |desk| {
        let last = desk.program.windows().last().copied().expect("a window");
        second = last;
        last > first
    });
    desk.press(second, 'a');
    desk.press(second, 'r');
    desk.wait_for_jobs();
    let texts = ["dst/a", "dst/b", "dst/c"].map(|name| desk.text_of(name));
    assert_eq!(texts, ["hello", "new", "new"]);
    assert_eq!(desk.program.windows(), [id], "no window of the job is left");
}

#[test]
fn a_job_goes_on_without_its_window() {
    let mut desk = Desk::new(&["f.txt", "sub/", "sub/f.txt"]);
    let id = desk.open(".");
    desk.select(id, "f.txt");
    desk.key(id, Key::Char('c'), CTRL);
    desk.select(id, "sub");
    desk.key(id, Key::Enter, PLAIN);
    desk.wait_at(id, &desk.place("sub"));
    desk.key(id, Key::Char('v'), CTRL);
    let question = desk.dialog("Copying");
    desk.program.close(id);
    desk.step();
    assert!(desk.program.is_open(question));
    assert!(desk.program.is_held(), "the program waits for it");
    desk.press(question, 'k');
    desk.wait_for_jobs();
    assert!(desk.has("sub/f (1).txt"));
    assert_eq!(desk.program.windows().len(), 0);
    assert!(!desk.program.is_held());
}

#[test]
fn closing_a_question_cancels() {
    let mut desk = Desk::new(&["f.txt", "sub/", "sub/f.txt"]);
    let id = desk.open(".");
    desk.select(id, "f.txt");
    desk.key(id, Key::Char('x'), CTRL);
    desk.select(id, "sub");
    desk.key(id, Key::Enter, PLAIN);
    desk.wait_at(id, &desk.place("sub"));
    desk.key(id, Key::Char('v'), CTRL);
    let question = desk.dialog("Moving");
    desk.key(question, Key::Escape, PLAIN);
    desk.wait_for_jobs();
    assert_eq!(desk.program.windows(), [id], "that isn't an error");
    assert!(desk.has("f.txt"));
    assert_ne!(desk.clipboard.formats().count(), 0, "it can still be pasted");
}

#[test]
fn a_job_ends_when_nobody_is_left_to_ask() {
    let mut desk = Desk::new(&["f.txt", "sub/", "sub/f.txt"]);
    let id = desk.open("sub");
    let path = desk.files().join("f.txt").display().to_string();
    desk.clipboard =
        Offer::new().format("text/uri-list", move || format!("file://{path}\r\n").into_bytes());
    desk.key(id, Key::Char('v'), CTRL);
    desk.dialog("Copying");
    // As `main` does when the windows failed.
    desk.underway.leave_alone();
    desk.underway.wait();
    assert_eq!(desk.text_of("sub/f.txt"), "hello");
}

#[test]
fn new_things_get_a_name_that_is_free() {
    let mut desk = Desk::new(&["New Folder/", "run.sh"]);
    let id = desk.open(".");
    // The menu of the folder itself, on the status line.
    let below = Point::new(20, 420);
    desk.click(id, below, MouseButton::Right);
    assert!(desk.has_menu(id));
    let place = desk.place(".");
    let items: Arc<[logic::Item]> = Arc::new([]);
    desk.key(id, Key::Escape, PLAIN);
    for (act, title) in
        [(app::Act::CreateFolder, "Create Folder"), (app::Act::CreateFile, "Create File")]
    {
        let chosen =
            app::Chosen { act, label: String::new(), items: items.clone(), here: place.clone() };
        // As if chosen in the menu, which has it at a place that settings change.
        let ui = desk.program.window(id).expect("open");
        let menu = paranoid_ui::Menu::new()
            .item(paranoid_ui::MenuItem::new("x", Message::Chosen(Arc::new(chosen))));
        ui.open_menu(menu);
        desk.choose(id, 1);
        let dialog = desk.dialog(title);
        desk.key(dialog, Key::Enter, PLAIN);
        desk.wait_for_jobs();
    }
    assert!(desk.files().join("New Folder (1)").is_dir());
    assert!(desk.files().join("New File").is_file());
}

#[test]
fn what_is_no_file_is_pasted_as_a_new_one() {
    let mut desk = Desk::new(&["Pasted text.txt"]);
    let id = desk.open(".");
    desk.key(id, Key::Char('v'), CTRL);
    assert_eq!(desk.seen(id).status, "Nothing to paste");
    desk.clipboard = Offer::new().text("some words");
    desk.key(id, Key::Char('v'), CTRL);
    let dialog = desk.dialog("Save");
    desk.key(dialog, Key::Enter, PLAIN);
    desk.wait_selected(id, &["Pasted text (1).txt"]);
    assert_eq!(desk.text_of("Pasted text (1).txt"), "some words");
    // A picture is better than its text.
    desk.clipboard = Offer::new().text("a cat").format("image/png", || vec![1, 2, 3]);
    desk.key(id, Key::Char('v'), CTRL);
    let dialog = desk.dialog("Save");
    // The name without its extension is what typing replaces.
    desk.letters(dialog, "cat");
    desk.key(dialog, Key::Enter, PLAIN);
    desk.wait_selected(id, &["cat.png"]);
    assert_eq!(fs::read(desk.files().join("cat.png")).expect("a file"), [1, 2, 3]);
    // Cancelled, nothing comes of it.
    desk.wait_for_jobs();
    desk.key(id, Key::Char('v'), CTRL);
    let dialog = desk.dialog("Save");
    desk.key(dialog, Key::Escape, PLAIN);
    assert!(!desk.program.is_open(dialog));
    assert_eq!(desk.underway.count(), 0);
}

#[test]
fn a_job_that_fails_says_why() {
    let mut desk = Desk::new(&["a.txt", "b.txt"]);
    let id = desk.open(".");
    desk.select(id, "a.txt");
    desk.key(id, Key::F(2), PLAIN);
    let rename = desk.dialog("Rename");
    desk.letters(rename, "b");
    desk.key(rename, Key::Enter, PLAIN);
    let error = desk.dialog("Renaming failed");
    desk.key(error, Key::Enter, PLAIN);
    assert_eq!((desk.text_of("a.txt"), desk.program.windows()), ("hello".to_owned(), vec![id]));
}

/// With `QUOIN_PICTURES` set to a folder, a window with all its parts is kept there.
#[test]
fn a_window_with_everything_in_it() {
    let mut desk = Desk::new(&["one/", "one/two/", "one/two/three/", "one/a.txt", "a.txt"]);
    let id = desk.open("one/two/three");
    desk.key(id, Key::Up, ALT);
    desk.key(id, Key::Up, ALT);
    desk.key(id, Key::Char('t'), CTRL);
    desk.wait_at(id, &desk.place("one"));
    desk.wait("the icons", |desk| folder_pixels(desk) >= 80);
    desk.keep("window");
    desk.key(id, Key::Char('l'), CTRL);
    desk.keep("typing");
    desk.key(id, Key::Escape, PLAIN);
    desk.select(id, "a.txt");
    desk.key(id, Key::Char('c'), CTRL);
    desk.key(id, Key::Up, ALT);
    desk.wait_at(id, &desk.place("."));
    desk.key(id, Key::Char('v'), CTRL);
    let question = desk.dialog("Copying");
    desk.keep("question");
    desk.press(question, 'c');
    desk.wait_for_jobs();
}

#[test]
fn what_was_copied_meanwhile_stays_on_the_clipboard() {
    let mut desk = Desk::new(&["f.txt", "sub/", "sub/f.txt"]);
    let id = desk.open(".");
    desk.select(id, "f.txt");
    desk.key(id, Key::Char('x'), CTRL);
    desk.select(id, "sub");
    desk.key(id, Key::Enter, PLAIN);
    desk.wait_at(id, &desk.place("sub"));
    desk.key(id, Key::Char('v'), CTRL);
    let question = desk.dialog("Moving");
    let other = b"cut\n\t/something/else".to_vec();
    let format = "x-special/quoin-locations";
    desk.clipboard = Offer::new().format(format, move || other.clone());
    desk.press(question, 'r');
    desk.wait_for_jobs();
    assert!(!desk.has("f.txt"));
    assert_eq!(desk.clipboard.formats().collect::<Vec<_>>(), [format]);
}

#[test]
fn a_job_that_takes_long_shows_and_can_be_cancelled() {
    let mut desk = Desk::new(&["f.txt"]);
    let host = Host::new("ws").expect("a host");
    // That machine never answers.
    let there = Place::there(&host, "/x".as_ref()).expect("a place");
    desk.quoin.open(&mut desk.program, &there, Vec::new()).expect("a window");
    let id = *desk.program.windows().last().expect("a window");
    let path = desk.files().join("f.txt").display().to_string();
    let uris = move || format!("file://{path}\r\n").into_bytes();
    desk.clipboard = Offer::new().format("text/uri-list", uris);
    desk.key(id, Key::Char('v'), CTRL);
    assert_eq!(desk.program.windows(), [id], "not at once: most jobs are done by then");
    let progress = desk.dialog("Copying");
    desk.keep("progress");
    desk.press(progress, 'c');
    desk.wait_for_jobs();
    assert_eq!(desk.program.windows(), [id]);
}

#[test]
fn enter_held_on_opens_one_folder_and_no_more() {
    let mut desk = Desk::new(&["a/b/c/"]);
    let id = desk.open("a");
    desk.key(id, Key::Home, PLAIN);
    desk.key(id, Key::Enter, PLAIN);
    desk.wait_at(id, &desk.place("a/b"));
    desk.key(id, Key::Home, PLAIN);
    desk.event(id, Event::KeyRepeats);
    desk.key(id, Key::Enter, PLAIN);
    desk.event(id, Event::KeyDown(None));
    assert!(desk.path(id).ends_with("|a|[b]"), "held on, it went to {}", desk.path(id));
    desk.key(id, Key::Enter, PLAIN);
    desk.wait_at(id, &desk.place("a/b/c"));
}

#[test]
fn a_click_on_the_status_line_shows_all_of_it() {
    let long = format!("{}.txt", ["many words"; 20].join(" "));
    let mut desk = Desk::new(&[&long, "z.txt"]);
    let id = desk.open(".");
    let files = desk.seen(id).files;
    let height = |desk: &mut Desk| {
        desk.step();
        desk.program.window(id).expect("open").rect(files).expect("a view").h()
    };
    desk.key(id, Key::Home, PLAIN);
    let (before, whole) = (height(&mut desk), desk.seen(id).status);
    assert!(whole.starts_with(&long), "{whole}");
    let cut = desk.status_lines(id);
    assert!(cut.len() == 1 && cut.concat().ends_with('…'), "{cut:?}");
    let below = Point::new(20, 425);
    desk.click(id, below, MouseButton::Left);
    let lines = desk.status_lines(id);
    assert!(lines.len() > 1, "{lines:?}");
    let words = |text: &str| text.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(words(&lines.join(" ")), words(&whole), "nothing is left out");
    assert!(height(&mut desk) < before, "the files make room");
    desk.keep("status-all");
    // The keyboard is with the files still. What is said now needs one line.
    desk.key(id, Key::End, PLAIN);
    assert_eq!(desk.selected(id), ["z.txt"]);
    assert_eq!(desk.status_lines(id), [desk.seen(id).status]);
    desk.click(id, below, MouseButton::Left);
    desk.key(id, Key::Home, PLAIN);
    assert_eq!(desk.status_lines(id), cut);
    assert_eq!(height(&mut desk), before);
}

#[test]
fn one_line_of_status_stays_where_it_is_when_all_is_shown() {
    let mut desk = Desk::new(&["a.txt"]);
    let id = desk.open(".");
    desk.step();
    let whole = desk.seen(id).status;
    assert_eq!(desk.status_lines(id), [whole.as_str()]);
    let before = desk.canvas.to_ppm();
    desk.click(id, Point::new(20, 425), MouseButton::Left);
    assert_eq!(desk.status_lines(id), [whole.as_str()]);
    assert!(desk.canvas.to_ppm() == before, "not a pixel moves");
}

#[test]
fn every_part_of_the_status_line_can_be_read() {
    let mut desk = Desk::new(&["a.txt"]);
    let id = desk.open(".");
    let summary = format!("main ↑2 · 201 modified · 188 untracked{}", " · 1 more".repeat(12));
    let line = desk.seen(id).status_line;
    let show = |line: &mut StatusLine| line.show_git(summary.clone(), "About git".to_owned());
    // Git's own news of the folder may come in between, that there is none.
    let mut lines = Vec::new();
    desk.wait("git's part is there", |desk| {
        desk.program.window(id).expect("open").update_view(line, show).expect("a view");
        lines = desk.status_lines(id);
        lines.last().is_some_and(|git| git.starts_with("main ↑2") && git.ends_with('…'))
    });
    // It has far too much to say, and what is said of the folder is all there.
    assert_eq!(lines.first(), Some(&desk.seen(id).status));
    let ui = desk.program.window(id).expect("open");
    let rect = ui.rect(line).expect("a view");
    let at = Point::new(rect.w().saturating_sub(30), rect.h() / 2);
    let tip = ui.view(line).expect("a view").tip(at).map(|(_, text)| text);
    assert_eq!(tip, Some(format!("{summary}. About git")));
    desk.keep("status-git");
}

#[test]
fn what_went_well_goes_by_itself() {
    let mut desk = Desk::new(&[]);
    desk.answer(&["a.txt"]);
    let id = desk.open_there("");
    let copy = desk.copy_of(id, "a.txt");
    desk.wait_activity(id, "Opened a.txt from ws");
    desk.wait_out(Duration::from_secs(9));
    assert_eq!(desk.seen(id).activity, "Opened a.txt from ws");
    desk.wait_out(Duration::from_secs(1));
    assert_eq!(desk.seen(id).activity, "");
    // That something is safe over there stays to be read.
    desk.save(&copy, "edited");
    desk.wait_activity(id, "Saved a.txt to ws at ");
    desk.wait_out(Duration::from_secs(60));
    assert!(desk.seen(id).activity.starts_with("Saved a.txt"));
}

#[test]
fn folders_without_room_are_behind_a_button() {
    let long = "a folder with quite a long name";
    let names: Vec<String> = (1..=5).map(|number| format!("{long} {number}")).collect();
    let deep = names.join("/");
    let mut desk = Desk::new(&[&format!("{deep}/")]);
    let id = desk.open(&deep);
    let path = desk.path(id);
    assert!(path.starts_with("…|"), "{path}");
    assert!(path.ends_with(&format!("[{long} 5]")), "{path}");
    let at = desk.path_at(id, "…");
    desk.click(id, at, MouseButton::Left);
    assert!(desk.has_menu(id));
    // The root of all.
    desk.choose(id, 1);
    desk.wait_at(id, &Place::here("/".as_ref()).expect("a place"));
    assert!(desk.path(id).starts_with("[File System]|"), "{}", desk.path(id));
    assert!(desk.path(id).ends_with("|…"), "{}", desk.path(id));
}

#[test]
fn a_machine_that_cant_be_reached_is_said() {
    let config = "[General]\nTerminalRun=TERMINAL %c\n";
    let mut desk = Desk::with_config(&["a.txt"], config);
    let id = desk.open(".");
    let host = Host::new("ws").expect("a name");
    let there = Place::there(&host, "/data".as_ref()).expect("a place");
    desk.quoin.open(&mut desk.program, &there, Vec::new()).expect("a window");
    let far = *desk.program.windows().last().expect("a window");
    desk.step();
    assert_eq!(desk.seen(far).status, "Connecting to ws…");
    // While all is well, there is nothing to press.
    desk.press(far, 'l');
    let ran = desk.root.join("note.ran");
    let lose = |desk: &mut Desk, needs_login| {
        let error = Error::new(Kind::Failed, "Permission denied");
        let news = News::Lost(Ended { error, needs_login });
        let news = Message::News { window: far, visit: 1, news };
        desk.program.proxy().send(news).expect("a program");
        desk.step();
    };
    lose(&mut desk, false);
    assert_eq!(desk.seen(far).status, "Disconnected from ws. Reconnecting…");
    desk.keep("trouble");
    desk.press(far, 'l');
    assert!(!ran.exists(), "logging in doesn't help there");
    lose(&mut desk, true);
    desk.press(far, 'l');
    desk.wait("a terminal", |_| ran.exists());
    let text = fs::read_to_string(&ran).expect("its note");
    assert!(text.contains("ws"), "{text}");
    assert_eq!(desk.seen(id).place, desk.place("."), "the other window has nothing to do with it");
}

/// Stands for the desktop's devices: notes what it is told to do.
#[derive(Debug, Default)]
struct Hand(Mutex<Vec<String>>);

impl Drives for Hand {
    fn act(&self, id: DeviceId, act: DriveAct) -> bool {
        lock(&self.0).push(format!("{act:?} {id:?}"));
        true
    }

    fn reply(self: Arc<Self>, _: DeviceId, reply: Reply) {
        let reply = match reply {
            Reply::Password { user, domain, password, is_kept } => {
                format!("{user}/{domain}/{password}/{is_kept}")
            }
            Reply::Choice(_) | Reply::Cancel => format!("{reply:?}"),
        };
        lock(&self.0).push(reply);
    }
}

const STICK: DeviceId = DeviceId::new(7);

/// Copies are looked at all the time, and are kept for a program that isn't seen.
fn patience() -> Patience {
    Patience {
        look: Duration::from_millis(20),
        survey: Duration::from_millis(40),
        unseen: Duration::from_millis(300),
        ..Patience::default()
    }
}

impl Desk {
    /// From now on the other machine answers, and has these. The application goes on with what it has
    /// opened, until the file "note.stays" is gone.
    fn answer(&mut self, names: &[&str]) {
        make(&self.root, &["there/"]);
        make(&self.root.join("there"), names);
        fs::remove_file(self.root.join("mode")).expect("ours");
        make(&self.root, &["note.stays"]);
        self.quoin.watch_copies(&mut self.program, patience(), None);
    }

    fn there(&self, name: &str) -> Place {
        let host = Host::new("ws").expect("a name");
        Place::there(&host, &self.root.join("there").join(name)).expect("a place")
    }

    fn text_there(&self, name: &str) -> String {
        fs::read_to_string(self.root.join("there").join(name)).unwrap_or_default()
    }

    fn open_there(&mut self, name: &str) -> WindowId {
        let place = self.there(name);
        self.quoin.open(&mut self.program, &place, Vec::new()).expect("a window");
        let id = *self.program.windows().last().expect("a window");
        self.wait_at(id, &place);
        id
    }

    /// Presses Enter on a file, and says where the copy is that the application got.
    fn copy_of(&mut self, id: WindowId, name: &str) -> String {
        self.select(id, name);
        self.key(id, Key::Enter, PLAIN);
        let is_launch = |order: &Order| matches!(order, Order::Launch(..));
        self.wait("a launch", |desk| desk.orders.iter().any(is_launch));
        self.launched().pop().expect("a file")
    }

    fn wait_activity(&mut self, id: WindowId, start: &str) {
        self.wait(start, |desk| desk.seen(id).activity.starts_with(start));
    }

    fn edited(&mut self, id: WindowId) -> Vec<String> {
        let all = self.items(id, |item| (item.is_edited, item.row.shown().into_owned()));
        all.into_iter().filter(|(is_edited, _)| *is_edited).map(|(_, name)| name).collect()
    }

    fn save(&self, copy: &str, text: &str) {
        assert!(copy.starts_with(&self.root.display().to_string()), "{copy}");
        std::thread::sleep(Duration::from_millis(20)); // for another time of change
        // Whole, as editors do. What stays the same for two looks counts as saved, and here they are so close
        // together that half of a slow write would.
        let whole = self.root.join("whole");
        fs::write(&whole, text).expect("written");
        fs::rename(whole, copy).expect("it can be saved");
    }
}

#[test]
fn what_is_saved_goes_back_where_it_came_from() {
    let mut desk = Desk::new(&[]);
    desk.answer(&["a.txt", "b.txt", "sub/", "sub/a.txt"]);
    let id = desk.open_there("");
    let copy = desk.copy_of(id, "a.txt");
    assert!(copy.ends_with("/a.txt"), "{copy}");
    assert_eq!(fs::read_to_string(&copy).expect("a copy"), "hello");
    desk.wait_activity(id, "Opened a.txt from ws");
    assert_eq!(desk.edited(id), ["a.txt"]);
    desk.save(&copy, "edited");
    desk.wait_activity(id, "Saved a.txt to ws at ");
    assert_eq!(desk.text_there("a.txt"), "edited");
    desk.keep("edited");
    // Opened again: the same copy, as two would overwrite each other.
    assert_eq!(desk.copy_of(id, "a.txt"), copy);

    // The menu leads back to it.
    let sub = desk.there("sub");
    desk.select(id, "sub");
    desk.key(id, Key::Enter, PLAIN);
    desk.wait_at(id, &sub);
    assert_eq!(desk.edited(id), Vec::<String>::new(), "another one of that name");
    let menu = desk.seen(id).main_menu;
    let rect = desk.program.window(id).expect("open").rect(menu).expect("a button");
    desk.click(id, Point::new(rect.center(1), rect.middle(1)), MouseButton::Left);
    desk.letters(id, "f");
    desk.key(id, Key::Right, PLAIN);
    desk.key(id, Key::Enter, PLAIN);
    let home = desk.there("");
    desk.wait_at(id, &home);
    desk.wait_selected(id, &["a.txt"]);
    assert_eq!(desk.edited(id), ["a.txt"]);

    // It changed there, too.
    std::thread::sleep(Duration::from_millis(20));
    fs::write(desk.root.join("there/a.txt"), "theirs").expect("written");
    desk.save(&copy, "mine");
    let question = desk.dialog("Uploading");
    desk.keep("upload");
    desk.press(question, 'k');
    desk.wait_activity(id, "Saved a.txt to ws as “a (1).txt” at ");
    assert_eq!(
        (desk.text_there("a.txt"), desk.text_there("a (1).txt")),
        ("theirs".into(), "mine".into())
    );
    desk.wait("the question is gone", |desk| desk.program.windows() == [id]);
}

#[test]
fn another_machine_is_worked_on_as_this_one_is() {
    let config = "[Action zip]\nName=Zip\nTypes=*\nCommand=false\nRemoteCommand=cp %f zipped\n";
    let mut desk = Desk::with_config(&["here.txt"], config);
    desk.answer(&["a.txt", "sub/"]);
    let id = desk.open_there("");
    // From here to there, and what was pasted is selected.
    let here = desk.open(".");
    desk.select(here, "here.txt");
    desk.key(here, Key::Char('c'), CTRL);
    desk.key(id, Key::Char('v'), CTRL);
    desk.wait_selected(id, &["here.txt"]);
    assert_eq!(desk.text_there("here.txt"), "hello");
    // And back.
    desk.select(id, "a.txt");
    desk.key(id, Key::Char('x'), CTRL);
    desk.key(here, Key::Char('v'), CTRL);
    desk.wait_selected(here, &["a.txt"]);
    desk.wait_for_jobs();
    assert!(desk.has("a.txt") && !desk.root.join("there/a.txt").exists());

    // An action runs over there, in the folder.
    desk.select(id, "here.txt");
    desk.key(id, Key::Menu, PLAIN);
    desk.letters(id, "z");
    if desk.has_menu(id) {
        desk.key(id, Key::Enter, PLAIN);
    }
    desk.wait("it runs", |desk| desk.names(id).contains(&"zipped".to_owned()));
    desk.key(id, Key::F(2), PLAIN);
    let dialog = desk.dialog("Rename");
    desk.retype(dialog, "new.txt");
    desk.key(dialog, Key::Enter, PLAIN);
    desk.wait_selected(id, &["new.txt"]);
    desk.key(id, Key::Enter, ALT);
    let window = desk.dialog("new.txt Properties");
    desk.wait("it is read", |desk| field(desk, window, "Name").is_some());
    let there = desk.there("").to_string();
    assert_eq!(field(&desk, window, "Location"), Some(there));
    assert_eq!(field(&desk, window, "Size").as_deref(), Some("5 bytes (5 bytes)"));
    desk.program.close(window);
    desk.key(id, Key::Delete, SHIFT);
    let dialog = desk.dialog("Delete");
    desk.press(dialog, 'd');
    desk.wait("it is gone", |desk| desk.names(id) == ["sub", "zipped"]);
}

#[test]
fn it_goes_on_until_the_last_file_is_closed() {
    let mut desk = Desk::new(&[]);
    desk.answer(&["a.txt"]);
    let id = desk.open_there("");
    let copy = desk.copy_of(id, "a.txt");
    desk.program.close(id);
    let notice = desk.dialog("Quoin");
    desk.keep("goes-on");
    desk.press(notice, 'o');
    desk.step();
    assert_eq!(desk.program.windows(), []);
    assert!(desk.program.is_held(), "the program waits for it");
    desk.save(&copy, "late");
    desk.wait("it is sent", |desk| desk.text_there("a.txt") == "late");
    fs::remove_file(desk.root.join("note.stays")).expect("ours");
    desk.wait("the end", |desk| !desk.program.is_held());
}

const FILES: [&str; 2] = ["x-special/quoin-locations", "text/uri-list"];

impl Desk {
    /// Presses on an item and moves off with it: the number of the drag, and its formats.
    fn drag(&mut self, id: WindowId, name: &str) -> (u64, Vec<String>) {
        let from = self.at(id, name);
        // Not the second click of two.
        self.key(id, Key::Escape, PLAIN);
        self.event(id, Event::Pressed(from, MouseButton::Left, PLAIN, 0));
        for step in [1, 30] {
            let to = Point::new(from.x.saturating_add(step), from.y);
            self.event(id, Event::PointerMoved(to));
        }
        self.obey();
        let drag = std::mem::take(&mut self.orders).into_iter().find_map(|order| {
            if let Order::Drag(_, number, plan) = order {
                Some((number, plan.formats))
            } else {
                None
            }
        });
        drag.expect("a drag")
    }

    fn over(at: Point) -> DragOver {
        let formats = FILES.map(str::to_owned).to_vec();
        DragOver { at, formats, actions: vec![Action::Copy, Action::Ask], asked: Action::Copy }
    }

    fn drag_over(&mut self, id: WindowId, at: Point) -> Option<Action> {
        let said = self.program.drag_over(&mut self.quoin, id, Self::over(at));
        said.expect("no error")
    }

    /// Drops these files there. False if that is refused.
    fn drop_at(&mut self, id: WindowId, at: Point, names: &[&str]) -> bool {
        let over = Self::over(at);
        self.drag_over(id, at);
        let read = self.program.dropped(&mut self.quoin, id, &over, None).expect("no error");
        let Some((number, _)) = read else { return false };
        let uri = |name: &&str| format!("file://{}\r\n", self.files().join(name).display());
        let bytes = names.iter().map(uri).collect::<String>().into_bytes();
        self.arrives(id, number, FILES[1], bytes);
        true
    }

    fn arrives(&mut self, id: WindowId, number: u64, format: &str, bytes: Vec<u8>) {
        let got = Got::Data { format: format.to_owned(), bytes };
        let answered = self.program.clipboard_answer(&mut self.quoin, id, number, got);
        answered.expect("no error");
        self.step();
    }

    /// Drops something of a browser's there, which it has in this format.
    fn drop_content(&mut self, id: WindowId, at: Point, format: &str, text: &str) {
        let formats = vec!["text/x-moz-url".to_owned(), format.to_owned()];
        let over = DragOver { formats, ..Self::over(at) };
        let said = self.program.drag_over(&mut self.quoin, id, over.clone()).expect("no error");
        assert_eq!(said, Some(Action::Ask), "{format}");
        let read = self.program.dropped(&mut self.quoin, id, &over, None).expect("no error");
        let (number, _) = read.expect("it is taken");
        self.arrives(id, number, format, text.as_bytes().to_vec());
    }

    /// Another program asks for what is dragged. None until there is an answer.
    fn ask_for(&mut self, drag: u64, request: u64) {
        let format = FILES[1].to_owned();
        let asked = self.program.drag_wanted(&mut self.quoin, drag, request, format, true);
        asked.expect("no error");
    }

    fn given(&mut self, request: u64) -> Option<String> {
        let mut given = None;
        self.wait("what was asked for", |desk| {
            given = desk.orders.iter().find_map(|order| {
                let Order::Give(number, bytes) = order else { return None };
                (*number == request).then(|| bytes.clone())
            });
            given.is_some()
        });
        given.flatten().map(|bytes| String::from_utf8(bytes).expect("text"))
    }

    fn end_drag(&mut self, drag: u64, end: DragEnd) {
        self.program.drag_ended(&mut self.quoin, drag, end, None).expect("no error");
        self.step();
    }

    /// Folders that were made for copies of files of other machines.
    fn copies(&self) -> usize {
        let folder = self.root.join("home/.cache/quoin/remote");
        let all = fs::read_dir(folder).into_iter().flatten().flatten();
        all.filter(|entry| entry.path().is_dir()).count()
    }
}

#[test]
fn nothing_that_is_dropped_moves_before_the_user_says_so() {
    let mut desk = Desk::new(&["a.txt", "b.txt", "sub/", "sub/deep/"]);
    let id = desk.open("sub");
    let nowhere = Point::new(300, 200);
    assert_eq!(desk.drag_over(id, nowhere), Some(Action::Ask));
    let deep = desk.at(id, "deep");
    assert!(desk.drop_at(id, deep, &["a.txt"]));
    desk.keep("dropped");
    assert!(desk.has_menu(id));
    desk.key(id, Key::Escape, PLAIN);
    assert!(desk.drop_at(id, deep, &["a.txt"]));
    // Move, copy, cancel.
    desk.choose(id, 3);
    desk.wait_for_jobs();
    assert!(desk.has("a.txt") && !desk.has("sub/deep/a.txt"));

    assert!(desk.drop_at(id, deep, &["a.txt"]));
    desk.choose(id, 2);
    desk.wait("the copy", |desk| desk.has("sub/deep/a.txt"));
    desk.wait_for_jobs();
    assert!(desk.has("a.txt"));
    // Beside the files: into the folder that is shown.
    assert!(desk.drop_at(id, nowhere, &["b.txt"]));
    desk.choose(id, 1);
    desk.wait_selected(id, &["b.txt"]);
    desk.wait_for_jobs();
    assert!(!desk.has("b.txt") && desk.has("sub/b.txt"));

    // What is there already, stays without a question.
    assert!(desk.drop_at(id, nowhere, &["sub/b.txt"]));
    assert!(!desk.has_menu(id));
    assert_eq!(desk.seen(id).status, "Already in this folder");
    // The path takes it, too.
    let files = desk.path_at(id, "files");
    assert_eq!(desk.drag_over(id, files), Some(Action::Ask));
    desk.step();
    desk.keep("drop-on-path");
    assert!(desk.drop_at(id, files, &["sub/b.txt"]));
    desk.choose(id, 1);
    desk.wait("it moves", |desk| desk.has("b.txt"));
    desk.wait_for_jobs();
}

#[test]
fn what_a_browser_has_is_saved_once_it_has_a_name() {
    let mut desk = Desk::new(&["sub/"]);
    let id = desk.open(".");
    let nowhere = Point::new(300, 200);
    let sub = desk.at(id, "sub");
    let name = |desk: &mut Desk| {
        let dialog = desk.dialog("Save");
        desk.key(dialog, Key::Char('a'), CTRL);
        desk.key(dialog, Key::Char('c'), CTRL);
        (dialog, Desk::text(&desk.offered(), "text/plain;charset=utf-8"))
    };
    // Firefox has a link as text, and a picture as a list of addresses.
    let of_a_browser = [
        ("text/plain;charset=utf-8", "http://127.0.0.1:1/page/thing.txt", "thing.txt"),
        ("text/uri-list", "http://127.0.0.1:1/red.png\r\n", "red.png"),
    ];
    for (format, text, expected) in of_a_browser {
        desk.drop_content(id, nowhere, format, text);
        let (dialog, named) = name(&mut desk);
        assert_eq!(named, expected);
        desk.key(dialog, Key::Escape, PLAIN);
    }
    desk.drop_content(id, sub, "text/plain;charset=utf-8", "some words");
    let (dialog, _) = name(&mut desk);
    assert!(!desk.has("sub/Pasted text.txt"));
    desk.key(dialog, Key::Enter, PLAIN);
    desk.wait_for_jobs();
    assert_eq!(desk.text_of("sub/Pasted text.txt"), "some words");

    desk.drop_content(id, nowhere, "text/uri-list", "data:image/gif,x\r\n");
    assert_eq!(desk.seen(id).status, "Can't save what was dropped");
}

#[test]
fn what_is_selected_is_dragged_but_not_into_itself() {
    let mut desk = Desk::new(&["a.txt", "b.txt", "one/", "two/"]);
    let id = desk.open(".");
    // Pressing on one of several that are selected leaves them all selected.
    desk.key(id, Key::Char('a'), CTRL);
    let (drag, formats) = desk.drag(id, "one");
    assert_eq!(formats.get(..2), Some(FILES.map(str::to_owned).as_slice()));
    assert_eq!(desk.selected(id).len(), 4);
    let two = desk.at(id, "two");
    assert_eq!(desk.drag_over(id, two), None, "into itself");
    desk.ask_for(drag, 1);
    let uris = desk.given(1).expect("they are here");
    let uri = |name: &str| format!("file://{}\r\n", desk.files().join(name).display());
    assert_eq!(uris, ["one", "two", "a.txt", "b.txt"].map(uri).concat());
    desk.end_drag(drag, DragEnd::Cancelled);
    assert!(desk.has("a.txt"), "they are nobody's copies");

    desk.select(id, "a.txt");
    let (drag, _) = desk.drag(id, "a.txt");
    assert_eq!(desk.drag_over(id, Point::new(300, 200)), None, "where it is already");
    assert_eq!(desk.drag_over(id, two), Some(Action::Ask));
    desk.step();
    desk.keep("drop-on-folder");
    desk.end_drag(drag, DragEnd::Dropped(Action::Move));
    assert!(desk.has("a.txt"), "whatever the other program says");
    // The next one comes from somewhere else.
    assert_eq!(desk.drag_over(id, Point::new(300, 200)), Some(Action::Ask));
}

#[test]
fn a_file_of_another_machine_is_fetched_for_a_drop() {
    let mut desk = Desk::new(&[]);
    desk.answer(&["a.txt", "b.txt", "sub/"]);
    let id = desk.open_there("");
    desk.select(id, "sub");
    let (drag, formats) = desk.drag(id, "sub");
    assert!(!formats.contains(&FILES[1].to_owned()), "folders aren't fetched");
    desk.end_drag(drag, DragEnd::Cancelled);

    desk.select(id, "a.txt");
    let (drag, _) = desk.drag(id, "a.txt");
    assert_eq!(desk.copies(), 0, "nobody has asked for it");
    // One looks at it, but then it is dropped nowhere.
    desk.ask_for(drag, 1);
    assert!(desk.given(1).is_some());
    assert_eq!(desk.copies(), 1);
    desk.end_drag(drag, DragEnd::Cancelled);
    assert_eq!(desk.copies(), 0);

    let (drag, _) = desk.drag(id, "a.txt");
    desk.ask_for(drag, 2);
    let uri = desk.given(2).expect("a copy");
    desk.end_drag(drag, DragEnd::Dropped(Action::Copy));
    desk.wait_activity(id, "Dropped a.txt from ws: saves there go back");
    let copy = uri.trim_end().strip_prefix("file://").expect("a file").to_owned();
    desk.save(&copy, "edited");
    desk.wait_activity(id, "Saved a.txt to ws at ");
    assert_eq!(desk.text_there("a.txt"), "edited");

    // One that can't be had is refused, and nobody is asked.
    let secret = desk.root.join("there/b.txt");
    fs::set_permissions(&secret, PermissionsExt::from_mode(0o000)).expect("ours");
    desk.select(id, "b.txt");
    let (drag, _) = desk.drag(id, "b.txt");
    desk.ask_for(drag, 3);
    assert_eq!(desk.given(3), None);
    desk.wait_activity(id, "What was dragged couldn't be downloaded");
    assert_eq!(desk.program.windows(), [id]);
    assert_eq!(desk.copies(), 1);
}

#[test]
fn what_is_held_near_an_edge_scrolls() {
    let names: Vec<String> = (0..400).map(|number| format!("file-{number}.txt")).collect();
    let mut desk = Desk::new(&names.iter().map(String::as_str).collect::<Vec<_>>());
    let id = desk.open(".");
    let position = |desk: &mut Desk| {
        let files = desk.seen(id).files;
        let ui = desk.program.window(id).expect("open");
        (ui.view(files).expect("a view").view().scroll().position, ui.rect(files).expect("a view"))
    };
    let (start, files) = position(&mut desk);
    let edge = Point::new(files.right().saturating_sub(5), files.middle(1));
    desk.drag_over(id, edge);
    let ticks = |desk: &mut Desk| {
        for _ in 0..5 {
            let time = Duration::from_millis(40);
            desk.program.advance(&mut desk.quoin, time).expect("no error");
            desk.step();
        }
        position(desk).0
    };
    let scrolled = ticks(&mut desk);
    assert!(scrolled >= start.saturating_add(100), "{scrolled}");
    desk.program.drag_left(&mut desk.quoin, id).expect("no error");
    desk.step();
    assert_eq!(ticks(&mut desk), scrolled);
}

#[test]
fn what_was_never_sent_is_offered() {
    let mut desk = Desk::new(&["left/"]);
    let id = desk.open(".");
    let place = desk.there("a.txt");
    let edited = Edited {
        id: 1,
        name: "a.txt".into(),
        app: String::new(),
        copy: desk.files().join("left/a.txt"),
        asked: place.clone(),
        real: place,
    };
    let ask = |desk: &mut Desk| {
        desk.tell(Message::Edit(Arc::new(EditNews::Unsent(vec![edited.clone()]))));
        desk.dialog("Quoin")
    };
    let dialog = ask(&mut desk);
    desk.keep("unsent");
    // Closed without an answer: nothing is thrown away, and it is offered again another time.
    desk.key(dialog, Key::Escape, PLAIN);
    assert_eq!(desk.program.windows(), [id]);
    let dialog = ask(&mut desk);
    desk.press(dialog, 's');
    let left = desk.place("left");
    desk.wait_at(id, &left);
    assert_eq!(desk.seen(id).tabs, [desk.place("."), left]);
}

#[test]
fn what_cant_be_fetched_leaves_nothing_behind() {
    let mut desk = Desk::new(&[]);
    desk.answer(&["a.txt"]);
    let id = desk.open_there("");
    let secret = desk.root.join("there/a.txt");
    fs::set_permissions(&secret, PermissionsExt::from_mode(0o000)).expect("ours");
    desk.select(id, "a.txt");
    desk.key(id, Key::Enter, PLAIN);
    let question = desk.dialog("Downloading");
    desk.press(question, 's');
    desk.wait_activity(id, "Couldn't open a.txt from ws");
    assert_eq!(desk.edited(id), Vec::<String>::new());
    let copies = desk.root.join("home/.cache/quoin/remote");
    let left = fs::read_dir(&copies).expect("the folder of all copies");
    let left: Vec<_> = left.flatten().filter(|entry| entry.path().is_dir()).collect();
    assert!(left.is_empty(), "{left:?}");
}

impl Desk {
    fn tell(&mut self, message: Message) {
        self.program.proxy().send(message).expect("a program");
        self.step();
    }

    fn news(&mut self, news: DeviceNews) {
        self.tell(Message::DriveNews(news));
    }

    /// A stick, mounted at this folder or not.
    fn plug_in(&mut self, root: Option<PathBuf>) -> Arc<Hand> {
        let hand = Arc::new(Hand::default());
        let drives: Arc<dyn Drives> = Arc::<Hand>::clone(&hand);
        self.tell(Message::Drives(drives));
        let stick = Device {
            id: STICK,
            name: "STICK".to_owned(),
            can_open: true,
            can_unmount: root.is_some(),
            root,
            removal: Some(Removal::PowerOff),
        };
        self.news(DeviceNews::List(vec![stick]));
        hand
    }

    /// Chooses the nth thing to do with the stick, in the window's menu.
    fn with_stick(&mut self, id: WindowId, number: usize) {
        let menu = self.seen(id).main_menu;
        let rect = self.program.window(id).expect("open").rect(menu).expect("a button");
        self.click(id, Point::new(rect.center(1), rect.middle(1)), MouseButton::Left);
        assert!(self.has_menu(id));
        self.letters(id, "d");
        self.key(id, Key::Right, PLAIN);
        // Behind the file system.
        self.key(id, Key::Down, PLAIN);
        self.key(id, Key::Right, PLAIN);
        self.choose(id, number);
        self.step();
    }
}

fn done(hand: &Hand) -> Vec<String> {
    std::mem::take(&mut *lock(&hand.0))
}

#[test]
fn a_stick_is_opened_and_let_go() {
    let mut desk = Desk::new(&["stick/", "stick/deep/", "other/"]);
    let stick = desk.files().join("stick");
    let hand = desk.plug_in(None);
    let id = desk.open(".");
    desk.with_stick(id, 0);
    assert_eq!(done(&hand), ["Open DeviceId(7)"]);
    desk.news(DeviceNews::Ended(STICK, End::Opened(stick.clone())));
    let place = desk.place("stick");
    desk.wait_at(id, &place);
    // Every tab in it leaves before it goes, wherever it was in it.
    desk.key(id, Key::Char('t'), CTRL);
    desk.wait_at(id, &place);
    desk.select(id, "deep");
    desk.key(id, Key::Enter, PLAIN);
    let deep = desk.place("stick/deep");
    desk.wait_at(id, &deep);
    let hand = desk.plug_in(Some(stick.clone()));
    desk.with_stick(id, 2);
    assert_eq!(done(&hand), ["Remove DeviceId(7)"]);
    desk.news(DeviceNews::Leaving(stick));
    let root = desk.place(".");
    desk.wait_at(id, &root);
    assert_eq!(desk.seen(id).tabs, [root.clone(), root]);
    let error = Error::new(Kind::Failed, "It is busy");
    desk.news(DeviceNews::Ended(STICK, End::Failed(error)));
    let dialog = desk.dialog("Couldn't remove the device");
    desk.press(dialog, 'o');
    // One that the user knows of already isn't said again.
    desk.with_stick(id, 1);
    desk.news(DeviceNews::Ended(STICK, End::Told));
    assert_eq!(desk.program.windows(), [id]);
}

#[test]
fn a_password_is_asked_for_and_given_or_not() {
    let mut desk = Desk::new(&[]);
    let hand = desk.plug_in(None);
    let id = desk.open(".");
    let ask = |user: Option<&str>| {
        let question = Question::Password {
            text: "Enter a passphrase to unlock the volume".to_owned(),
            user: user.map(str::to_owned),
            domain: None,
            can_be_kept: true,
        };
        DeviceNews::Ask(STICK, question)
    };
    desk.with_stick(id, 0);
    desk.news(ask(None));
    let dialog = desk.dialog("Password");
    desk.letters(dialog, "sesame");
    desk.keep("password");
    desk.press(dialog, 'r');
    desk.press(dialog, 'n');
    assert_eq!(done(&hand), ["Open DeviceId(7)", "//sesame/true"]);
    assert!(!desk.program.is_open(dialog));
    // It was wrong. Escape, and it is given up.
    desk.news(ask(Some("me")));
    let dialog = desk.dialog("Password");
    desk.key(dialog, Key::Escape, PLAIN);
    desk.step();
    assert_eq!(done(&hand), ["Cancel"]);
    // Nobody wants it any more: closed, and not answered.
    desk.news(ask(None));
    let dialog = desk.dialog("Password");
    desk.news(DeviceNews::Unask(STICK));
    assert!(!desk.program.is_open(dialog));
    desk.step();
    assert_eq!(done(&hand), Vec::<String>::new());
    // The window that it is for closes, and so does the question.
    desk.news(ask(None));
    let second = desk.open(".");
    desk.program.close(id);
    desk.step();
    desk.step();
    assert_eq!(done(&hand), ["Cancel"]);
    // Another question for a window that is gone is not even shown.
    let choices = vec!["Unmount Anyway".to_owned(), "Cancel".to_owned()];
    let question = Question::Choice { text: "It is in use".to_owned(), choices };
    desk.news(DeviceNews::Ask(STICK, question.clone()));
    assert_eq!(done(&hand), ["Cancel"]);
    assert_eq!(desk.program.windows(), [second]);
    desk.news(DeviceNews::Ended(STICK, End::Told));
    // One of several.
    desk.with_stick(second, 1);
    desk.news(DeviceNews::Ask(STICK, question));
    let dialog = desk.dialog("Device");
    desk.key(dialog, Key::Tab, PLAIN);
    desk.key(dialog, Key::Enter, PLAIN);
    let given = done(&hand);
    assert_eq!(given.first().map(String::as_str), Some("Remove DeviceId(7)"));
    assert!(given.get(1).is_some_and(|reply| reply.starts_with("Choice")), "{given:?}");
}

const TAB: &str = "x-special/quoin-tab-2";
/// On the first tab of a window, left of its middle.
const FIRST_TAB: Point = Point::new(15, 15);
/// In the middle of the files.
const FILES_AT: Point = Point::new(300, 200);

impl Desk {
    /// A window with tabs on these folders, of which the first is shown.
    fn with_tabs(&mut self, shown: &str, others: &[&str]) -> WindowId {
        let id = self.open(shown);
        for name in others {
            self.key(id, Key::Char('t'), CTRL);
            self.key(id, Key::Char('l'), CTRL);
            let path = self.files().join(name).display().to_string();
            self.retype(id, &path);
            self.key(id, Key::Enter, PLAIN);
            let place = self.place(name);
            self.wait_at(id, &place);
        }
        for _ in others {
            self.key(id, Key::PageUp, CTRL);
        }
        let first = self.place(shown);
        self.wait_at(id, &first);
        id
    }

    /// Pulls the first tab down out of its bar: the number of the drag.
    fn pull(&mut self, id: WindowId) -> u64 {
        self.orders.clear();
        self.event(id, Event::Pressed(FIRST_TAB, MouseButton::Left, PLAIN, 0));
        for down in [30, 120] {
            let to = Point::new(FIRST_TAB.x, FIRST_TAB.y.saturating_add(down));
            self.event(id, Event::PointerMoved(to));
        }
        let drag = std::mem::take(&mut self.orders).into_iter().find_map(|order| {
            let Order::Drag(_, number, plan) = order else { return None };
            assert_eq!(plan.formats, [TAB], "nothing that other programs would take");
            Some(number)
        });
        drag.expect("a drag")
    }

    /// What a window gets that asks for the tab.
    fn tab_for(&mut self, drag: u64, request: u64, is_dropped: bool) -> Vec<u8> {
        let asked =
            self.program.drag_wanted(&mut self.quoin, drag, request, TAB.to_owned(), is_dropped);
        asked.expect("no error");
        self.given(request).expect("a tab").into_bytes()
    }

    /// Drops a tab there. False if that is refused.
    fn drop_tab(&mut self, id: WindowId, at: Point, bytes: Vec<u8>) -> bool {
        let formats = vec![TAB.to_owned()];
        let over = DragOver { at, formats, actions: vec![Action::Move], asked: Action::Move };
        self.program.drag_over(&mut self.quoin, id, over.clone()).expect("no error");
        let read = self.program.dropped(&mut self.quoin, id, &over, None).expect("no error");
        let Some((number, _)) = read else { return false };
        self.arrives(id, number, TAB, bytes);
        true
    }

    fn tabs(&self, id: WindowId) -> Vec<Place> {
        self.seen(id).tabs
    }
}

#[test]
fn a_tab_goes_to_a_window_of_another_quoin() {
    // Two programs, as two starts of Quoin are.
    let mut from = Desk::new(&["one/", "one/deep/", "two/"]);
    let mut to = Desk::new(&["here/"]);
    let id = from.with_tabs("one", &["two"]);
    let (one, deep, two) = (from.place("one"), from.place("one/deep"), from.place("two"));
    let at = from.at(id, "deep");
    from.click(id, at, MouseButton::Left);
    from.click(id, at, MouseButton::Left);
    from.wait_at(id, &deep);
    from.key(id, Key::Up, ALT);
    from.wait_at(id, &one);

    let drag = from.pull(id);
    let bytes = from.tab_for(drag, 1, true);
    let (other, here) = (to.open("here"), to.place("here"));
    assert!(to.drop_tab(other, FILES_AT, bytes), "it has no bar, and the files take it");
    to.wait_at(other, &one);
    assert_eq!(to.tabs(other), [here.clone(), one.clone()]);
    assert!(to.path(other).ends_with("[one]|deep"), "{}", to.path(other));
    assert!(to.orders.iter().any(|order| matches!(order, Order::Raise(id, _) if *id == other)));
    assert_eq!(from.tabs(id), [one.clone(), two.clone()], "until it is known to be there");
    from.end_drag(drag, DragEnd::Dropped(Action::Move));
    assert_eq!(from.tabs(id), *std::slice::from_ref(&two));
    from.key(id, Key::Char('T'), CTRL_SHIFT);
    assert_eq!(from.tabs(id), [two], "it was not closed");
    // Its history came along.
    to.key(other, Key::Left, ALT);
    to.wait_at(other, &deep);
    to.key(other, Key::Left, ALT);
    to.wait_at(other, &one);

    // Now it has a bar, which takes one at a place.
    let id = from.with_tabs("two", &["one"]);
    let drag = from.pull(id);
    let bytes = from.tab_for(drag, 2, true);
    assert!(to.drop_tab(other, FIRST_TAB, bytes));
    let two = from.place("two");
    to.wait_at(other, &two);
    assert_eq!(to.tabs(other), [two, here, one]);
}

#[test]
fn a_tab_that_nobody_takes_gets_a_window() {
    let mut desk = Desk::new(&["one/", "one/.hidden", "two/"]);
    let (one, two) = (desk.place("one"), desk.place("two"));
    let id = desk.with_tabs("one", &["two"]);
    desk.key(id, Key::Char('h'), CTRL);
    // The user gave up, or it may have arrived somewhere.
    for end in [DragEnd::Cancelled, DragEnd::Lost { given: true }, DragEnd::Lost { given: false }] {
        let drag = desk.pull(id);
        desk.end_drag(drag, end);
        assert_eq!(desk.tabs(id), [one.clone(), two.clone()], "{end:?}");
        assert_eq!(desk.program.windows().len(), 1, "{end:?}");
    }
    let ends = [
        (DragEnd::Nowhere, None),
        (DragEnd::Refused, None),
        // Programs that take anything: one asks for nothing, one asked only before the drop.
        (DragEnd::Dropped(Action::Move), None),
        (DragEnd::Dropped(Action::Copy), Some(false)),
    ];
    for (request, (end, asked)) in (10..).zip(ends) {
        let id = desk.with_tabs("one", &["two"]);
        desk.key(id, Key::Char('h'), CTRL);
        let before = desk.program.windows();
        let drag = desk.pull(id);
        if let Some(is_dropped) = asked {
            desk.tab_for(drag, request, is_dropped);
        }
        desk.end_drag(drag, end);
        assert_eq!(desk.tabs(id), *std::slice::from_ref(&two), "{end:?}");
        let new = desk.program.windows().into_iter().find(|id| !before.contains(id));
        let new = new.expect("a new window");
        desk.wait_at(new, &one);
        assert_eq!(desk.tabs(new), *std::slice::from_ref(&one), "{end:?}");
        assert_eq!(desk.names(new), [".hidden"], "it shows what it showed");
    }
}

#[test]
fn a_tab_dropped_on_its_own_window_stays_there() {
    let mut desk = Desk::new(&["one/", "two/"]);
    let (one, two) = (desk.place("one"), desk.place("two"));
    let id = desk.with_tabs("one", &["two"]);
    let drag = desk.pull(id);
    let bytes = desk.tab_for(drag, 1, true);
    assert!(desk.drop_tab(id, FILES_AT, bytes));
    desk.end_drag(drag, DragEnd::Dropped(Action::Copy));
    assert_eq!(desk.tabs(id), [one.clone(), two.clone()]);
    // On the bar it goes where it is dropped: behind the others.
    let drag = desk.pull(id);
    let bytes = desk.tab_for(drag, 2, true);
    assert!(desk.drop_tab(id, Point::new(600, FIRST_TAB.y), bytes));
    desk.end_drag(drag, DragEnd::Dropped(Action::Copy));
    assert_eq!(desk.tabs(id), [two, one]);
    assert_eq!(desk.program.windows().len(), 1);
}

#[test]
fn the_last_tab_takes_its_window_along() {
    let mut desk = Desk::new(&["one/", "two/"]);
    let (one, two) = (desk.place("one"), desk.place("two"));
    let id = desk.with_tabs("one", &["two"]);
    let other = desk.open("two");
    // The other tab is closed while this one is dragged.
    let drag = desk.pull(id);
    desk.key(id, Key::PageDown, CTRL);
    desk.key(id, Key::Char('w'), CTRL);
    assert_eq!(desk.tabs(id), *std::slice::from_ref(&one));
    desk.end_drag(drag, DragEnd::Nowhere);
    assert_eq!(desk.tabs(id), *std::slice::from_ref(&one), "it has a window of its own already");
    assert_eq!(desk.program.windows().len(), 2);

    desk.key(id, Key::Char('T'), CTRL_SHIFT);
    desk.key(id, Key::PageUp, CTRL);
    let drag = desk.pull(id);
    desk.key(id, Key::PageDown, CTRL);
    desk.key(id, Key::Char('w'), CTRL);
    let bytes = desk.tab_for(drag, 1, true);
    assert!(desk.drop_tab(other, FILES_AT, bytes));
    desk.end_drag(drag, DragEnd::Dropped(Action::Copy));
    assert_eq!(desk.tabs(other), [two, one]);
    assert!(!desk.program.is_open(id));
}

#[test]
fn what_is_no_tab_opens_none() {
    let mut desk = Desk::new(&["one/"]);
    let id = desk.open("one");
    assert!(desk.drop_tab(id, FILES_AT, b"rubbish".to_vec()));
    assert_eq!(desk.tabs(id).len(), 1);
    assert_eq!(desk.seen(id).status, "What was dropped is no tab of Quoin's");
}

impl Desk {
    /// Opens a file of the folder "files" in a tab, and waits until its application was started.
    fn open_document(&mut self, id: WindowId, name: &str) {
        self.select(id, name);
        self.key(id, Key::Enter, CTRL);
        assert_eq!(self.started(), ["--embedded"], "with nothing that could open a window");
        assert_eq!(self.seen(id).document.as_deref(), Some(name));
    }

    /// What the application for tabs was started with. It gets no token.
    fn started(&mut self) -> Vec<String> {
        let ran = self.root.join("note.ran");
        self.wait("the application runs", |_| ran.exists());
        let text = fs::read_to_string(&ran).expect("its note");
        fs::remove_file(ran).expect("ours");
        // It has greeted before it wrote that.
        self.program.hear_embeds(&mut self.quoin).expect("no error");
        self.step();
        text.lines().skip_while(|line| line.is_empty()).map(str::to_owned).collect()
    }

    /// An application shows a file in the tab that is shown, and has not ended.
    fn is_embedded(&mut self, id: WindowId) -> bool {
        let embed = self.seen(id).embed.expect("a view");
        let ui = self.program.window(id).expect("open");
        ui.view(embed).expect("a view").is_open()
    }

    /// Ends the applications, and waits until the toolkit has heard of it. Such have nothing against being closed.
    fn let_go(&mut self, is_so: impl Fn(&mut Self) -> bool) {
        let shows = self.root.join("note.shows");
        fs::remove_file(&shows).expect("ours");
        self.wait("it is closed", |desk| {
            desk.program.hear_embeds(&mut desk.quoin).expect("no error");
            is_so(desk)
        });
        fs::write(shows, "").expect("written");
    }

    /// The application of the tab that is shown says something.
    fn embedded(&mut self, id: WindowId, news: EmbedNews) {
        let tab = self.seen(id).tab;
        self.program
            .proxy()
            .send(Message::Embedded { window: id, tab, news })
            .expect("it is there");
        self.step();
    }
}

#[test]
fn a_file_is_shown_in_a_tab_over_its_folder() {
    let mut desk = Desk::with_editor(&["a.txt", "b.bin", "sub/"]);
    let here = desk.place(".");
    let id = desk.open(".");
    desk.select(id, "a.txt");
    assert!(
        !desk.root.join("note.ran").exists(),
        "nothing starts for a file that is only selected"
    );
    desk.open_document(id, "a.txt");
    let seen = desk.seen(id);
    assert_eq!((seen.tabs.len(), seen.active), (2, 1));
    desk.embedded(id, EmbedNews::Title("a.txt - Editor".to_owned()));
    desk.embedded(id, EmbedNews::Status("Line 1".to_owned()));
    let seen = desk.seen(id);
    assert_eq!(seen.document.as_deref(), Some("a.txt - Editor"));
    assert_eq!(seen.status, "Line 1");
    desk.embedded(id, EmbedNews::Progress { done: 1, of: 4 });
    assert_eq!(desk.seen(id).status, "25%");
    assert_eq!(desk.seen(id).tab_title.as_deref(), Some("a.txt"));
    desk.embedded(id, EmbedNews::Unsaved(true));
    desk.embedded(id, EmbedNews::File(PathBuf::from("/elsewhere/new.txt")));
    assert_eq!(desk.seen(id).tab_title.as_deref(), Some("*new.txt"));
    desk.embedded(id, EmbedNews::Progress { done: 0, of: 0 });

    // The way out is the folder, and only once the application agrees.
    let file = EmbedNews::File(desk.files().join("a.txt"));
    desk.embedded(id, file);
    desk.embedded(id, EmbedNews::Unused(Key::Left, ALT));
    assert!(desk.seen(id).document.is_some(), "it was only asked");
    desk.embedded(id, EmbedNews::Unused(Key::Left, ALT));
    assert!(desk.seen(id).document.is_some(), "asking twice is no answer");
    desk.let_go(|desk| desk.seen(id).document.is_none());
    desk.wait_at(id, &here);
    desk.wait_selected(id, &["a.txt"]);
    assert_eq!(desk.tabs(id).len(), 2);

    // What no application shows in a tab stays where it is, and folders open as ever.
    desk.select(id, "b.bin");
    desk.key(id, Key::Enter, CTRL);
    assert_eq!(desk.seen(id).status, "No application can show “b.bin” in a tab");
    assert_eq!(desk.tabs(id).len(), 2);
    desk.select(id, "sub");
    desk.key(id, Key::Enter, CTRL);
    let sub = desk.place("sub");
    desk.wait_at(id, &sub);
    assert_eq!(desk.tabs(id), [here.clone(), here, sub]);
}

#[test]
fn nothing_done_to_a_document_is_done_to_files() {
    let mut desk = Desk::with_editor(&["a.txt", "sub/"]);
    let id = desk.open(".");
    desk.open_document(id, "a.txt");
    // Otherwise there is nothing yet that could be lost. Nothing is drawn of it, so it is asked.
    let files = desk.seen(id).files;
    desk.wait("the file is selected beneath", |desk| {
        desk.program.window(id).expect("open").view(files).expect("a view").view().selected_len()
            == 1
    });
    let keys = [
        (Key::Delete, PLAIN),
        (Key::Delete, SHIFT),
        (Key::F(2), PLAIN),
        (Key::Char('x'), CTRL),
        (Key::Char('c'), CTRL),
        (Key::Char('v'), CTRL),
    ];
    // As what the application had no use for, and as what it never heard of since it has ended.
    for (key, held) in keys {
        desk.embedded(id, EmbedNews::Unused(key, held));
    }
    // Not by our word: only a view that has really ended lets the keys through.
    desk.let_go(|desk| !desk.is_embedded(id));
    for (key, held) in keys {
        desk.key(id, key, held);
    }
    desk.wait_for_jobs();
    assert!(desk.has("a.txt"));
    assert_eq!(desk.program.windows(), [id], "no question, and no name to type");
    assert_eq!(desk.offered().formats().count(), 0);
    assert!(desk.seen(id).document.is_some(), "it can be opened again");
    // Properties are only read, and are of the file.
    desk.embedded(id, EmbedNews::Unused(Key::Enter, ALT));
    desk.dialog("a.txt Properties");
}

#[test]
fn a_document_closes_when_its_application_agrees_or_cannot() {
    let mut desk = Desk::with_editor(&["a.txt"]);
    let id = desk.open(".");
    desk.open_document(id, "a.txt");
    desk.key(id, Key::Char('w'), CTRL);
    assert_eq!(desk.tabs(id).len(), 2, "it may have something unsaved");
    desk.let_go(|desk| desk.tabs(id).len() == 1);
    assert_eq!(desk.seen(id).document, None);

    // It comes back with its file.
    desk.key(id, Key::Char('T'), CTRL_SHIFT);
    assert_eq!(desk.started(), ["--embedded"]);
    assert_eq!(desk.seen(id).document.as_deref(), Some("a.txt"));
    // One that hangs is not waited for.
    desk.embedded(id, EmbedNews::Hangs(true));
    desk.embedded(id, EmbedNews::Hangs(false));
    desk.key(id, Key::Char('w'), CTRL);
    assert_eq!(desk.tabs(id).len(), 2);
    desk.embedded(id, EmbedNews::Hangs(true));
    desk.let_go(|desk| desk.tabs(id).len() == 1);
    desk.key(id, Key::Char('T'), CTRL_SHIFT);
    desk.started();
    desk.embedded(id, EmbedNews::Hangs(true));
    desk.key(id, Key::Char('w'), CTRL);
    assert_eq!(desk.tabs(id).len(), 1, "nobody is asked who was hanging before");

    // It can be opened anew after it ended.
    desk.key(id, Key::Char('T'), CTRL_SHIFT);
    desk.started();
    desk.embedded(id, EmbedNews::Title("*a.txt - Editor".to_owned()));
    desk.embedded(id, EmbedNews::Unsaved(true));
    desk.let_go(|desk| !desk.is_embedded(id));
    let seen = desk.seen(id);
    assert_eq!(seen.tab_title.as_deref(), Some("a.txt"), "no longer here to be saved");
    assert_eq!(seen.document.as_deref(), Some("a.txt"));
    let embed = desk.seen(id).embed.expect("a view");
    let ui = desk.program.window(id).expect("open");
    ui.update_view(embed, Embed::open_again).expect("it is there");
    desk.step();
    assert_eq!(desk.started(), ["--embedded"]);
    assert!(desk.is_embedded(id));
}

#[test]
fn a_window_closes_when_all_its_documents_may() {
    let mut desk = Desk::with_editor(&["a.txt", "b.txt"]);
    let id = desk.open(".");
    desk.open_document(id, "a.txt");
    let first = desk.seen(id).tab;
    desk.key(id, Key::PageUp, CTRL);
    desk.open_document(id, "b.txt");
    let second = desk.seen(id).tab;
    // By the button of the window manager, which is no command of ours.
    desk.event(id, Event::CloseRequested);
    assert!(desk.program.is_open(id), "they may have something unsaved");
    // The user keeps the one that is not in sight.
    let documents: Arc<[At]> = Arc::new([(id, second), (id, first)]);
    let stays = Some((id, first));
    desk.tell(Message::DocumentsClosed { window: id, documents, stays, then: Then::CloseWindow });
    assert!(desk.program.is_open(id));
    assert_eq!((desk.seen(id).tab, desk.tabs(id).len()), (first, 3));
    desk.let_go(|desk| !desk.program.is_open(id));

    // The same by the shortcut. One without documents closes at once.
    let id = desk.open(".");
    desk.open_document(id, "a.txt");
    desk.key(id, Key::Char('q'), CTRL);
    assert!(desk.program.is_open(id));
    desk.let_go(|desk| !desk.program.is_open(id));
    let id = desk.open(".");
    desk.event(id, Event::CloseRequested);
    assert!(!desk.program.is_open(id));
}

#[test]
fn a_stick_goes_after_the_documents_on_it() {
    let mut desk = Desk::with_editor(&["stick/", "stick/a.txt", "b.txt"]);
    let hand = desk.plug_in(Some(desk.files().join("stick")));
    let id = desk.open("stick");
    desk.open_document(id, "a.txt");
    desk.with_stick(id, 1);
    assert_eq!(done(&hand), Vec::<String>::new(), "a.txt may have something unsaved");
    desk.let_go(|desk| desk.seen(id).document.is_none());
    assert_eq!(done(&hand), ["Unmount DeviceId(7)"]);
    desk.news(DeviceNews::Ended(STICK, End::Told));

    // A document elsewhere is in nobody's way, until it is saved on the stick.
    let id = desk.open(".");
    desk.open_document(id, "b.txt");
    desk.with_stick(id, 1);
    assert_eq!(done(&hand), ["Unmount DeviceId(7)"]);
    desk.news(DeviceNews::Ended(STICK, End::Told));
    desk.embedded(id, EmbedNews::File(desk.files().join("stick/new.txt")));
    desk.with_stick(id, 1);
    assert_eq!(done(&hand), Vec::<String>::new());
}

#[test]
fn the_application_for_a_tab_is_the_usual_one_or_the_first() {
    let mut desk = Desk::with_editor(&["a.txt"]);
    let id = desk.open(".");
    let add = |desk: &Desk, id: &str, media: &str| {
        let application = Application::new(id, desk.root.join("note")).argument(id);
        let (id, media) = (id.to_owned(), vec![media.to_owned()]);
        let one = EmbedApp { id, application, media, reads_locked_in: true };
        desk.installed.borrow_mut().applications.push(one);
    };
    // "viewer.desktop" is what opens plain texts as a rule.
    add(&desk, "viewer", "text/plain");
    desk.select(id, "a.txt");
    desk.key(id, Key::Enter, CTRL);
    assert_eq!(desk.started(), ["viewer"]);
    // And what is installed while Quoin runs is found, and one that doesn't count is named.
    desk.key(id, Key::PageUp, CTRL);
    let refused = (PathBuf::from("/x/a.embedded"), Refused::Line(3));
    *desk.installed.borrow_mut() =
        AllInstalled { applications: Vec::new(), refused: vec![refused] };
    desk.select(id, "a.txt");
    desk.key(id, Key::Enter, CTRL);
    let why = "No application can show “a.txt” in a tab. /x/a.embedded: line 3 is wrong or missing";
    assert_eq!(desk.seen(id).status, why);
}

#[test]
fn a_document_opens_another_file_beside_it() {
    let mut desk = Desk::with_editor(&["a.txt", "sub/", "sub/c.txt", "b.bin"]);
    let id = desk.open(".");
    desk.open_document(id, "a.txt");
    for name in ["b.bin", "sub/c.txt"] {
        let file = EmbedFile::new(&desk.files().join(name), "").expect("a whole path");
        desk.embedded(id, EmbedNews::OpenOther { ask: 1, file });
    }
    let seen = desk.seen(id);
    assert_eq!((seen.tabs.len(), seen.active), (3, 2), "the one that can be shown");
    assert_eq!(seen.document.as_deref(), Some("c.txt"));
    assert_eq!(seen.tabs.last(), Some(&desk.place("sub")));
}

#[test]
fn a_file_that_is_shown_nowhere_here_leaves_no_tab() {
    let mut desk = Desk::with_editor(&["a.txt"]);
    let id = desk.open(".");
    desk.open_document(id, "a.txt");
    desk.embedded(id, EmbedNews::Elsewhere);
    assert_eq!(desk.tabs(id).len(), 1);
    desk.open_document(id, "a.txt");
    desk.embedded(id, EmbedNews::Refused("It is no text".to_owned()));
    assert_eq!(desk.tabs(id).len(), 1);
    assert_eq!(desk.seen(id).status, "Editor can't show “a.txt”: It is no text");
    // Alone in its window, it makes room for its folder.
    desk.open_document(id, "a.txt");
    desk.key(id, Key::PageUp, CTRL);
    desk.key(id, Key::Char('w'), CTRL);
    assert_eq!(desk.tabs(id).len(), 1);
    desk.embedded(id, EmbedNews::Refused("It is no text".to_owned()));
    assert_eq!(desk.seen(id).document, None);
    assert!(desk.program.is_open(id));
}

impl Desk {
    /// A window with a document in its first tab, which is shown, and a folder in the other.
    fn with_document(&mut self) -> WindowId {
        let id = self.open(".");
        self.open_document(id, "a.txt");
        self.key(id, Key::PageUp, CTRL);
        self.key(id, Key::Char('w'), CTRL);
        self.key(id, Key::Char('t'), CTRL);
        self.key(id, Key::PageUp, CTRL);
        assert!(self.seen(id).document.is_some());
        id
    }

    /// The window that is none of these.
    fn other_than(&self, known: &[WindowId]) -> Option<WindowId> {
        self.program.windows().into_iter().find(|id| !known.contains(id))
    }
}

#[test]
fn a_document_goes_to_a_window_of_another_quoin() {
    let (mut from, mut to) = (Desk::with_editor(&["a.txt"]), Desk::with_editor(&["here/"]));
    let (id, other) = (from.with_document(), to.open("here"));
    let drag = from.pull(id);
    let asked = from.program.drag_wanted(&mut from.quoin, drag, 1, TAB.to_owned(), false);
    asked.expect("no error");
    assert_eq!(from.given(1), None, "nobody gets the right to take it before the drop");

    let bytes = from.tab_for(drag, 2, true);
    assert!(to.drop_tab(other, FILES_AT, bytes.clone()));
    from.end_drag(drag, DragEnd::Dropped(Action::Move));
    let file = from.files().join("a.txt");
    assert_eq!(to.tabs(other).len(), 2);
    assert_eq!(to.seen(other).document.as_deref(), Some("a.txt"));
    assert!(to.is_embedded(other), "it is waited for");
    assert!(!to.root.join("note.ran").exists(), "nothing is started for it");
    assert_eq!((from.tabs(id).len(), from.is_embedded(id)), (2, true), "until it has gone");

    to.embedded(other, EmbedNews::File(file));
    to.embedded(other, EmbedNews::Unsaved(true));
    assert_eq!(to.seen(other).tab_title.as_deref(), Some("*a.txt"));
    from.embedded(id, EmbedNews::Moved);
    assert_eq!((from.tabs(id).len(), from.seen(id).document), (1, None));
    from.key(id, Key::Char('T'), CTRL_SHIFT);
    assert_eq!(from.seen(id).document, None, "it was not closed, and the folder before it was");

    // The ticket is good once: whoever comes with it again gets nothing, and the file isn't opened for that.
    from.program.hear_embeds(&mut from.quoin).expect("no error");
    assert!(to.drop_tab(other, FILES_AT, bytes));
    to.step();
    assert_eq!(to.tabs(other).len(), 2);
    let said = to.seen(other).status;
    assert!(said.starts_with("“a.txt” stays where it was: "), "{said}");
    assert!(!to.root.join("note.ran").exists());
}

#[test]
fn a_document_that_nobody_takes_gets_a_window() {
    let mut desk = Desk::with_editor(&["a.txt"]);
    let id = desk.with_document();
    for does_go in [false, true] {
        let drag = desk.pull(id);
        desk.end_drag(drag, DragEnd::Nowhere);
        let new = desk.other_than(&[id]).expect("a new window");
        assert_eq!(desk.seen(new).document.as_deref(), Some("a.txt"));
        assert!(desk.is_embedded(new) && desk.is_embedded(id));
        if does_go {
            desk.embedded(new, EmbedNews::Title("a.txt - Editor".to_owned()));
            desk.embedded(id, EmbedNews::Moved);
            assert_eq!((desk.tabs(id).len(), desk.seen(id).document), (1, None));
            // Once it is here, its end is that of any.
            desk.embedded(new, EmbedNews::Ended("It has ended.".to_owned()));
            assert_eq!(desk.seen(new).document.as_deref(), Some("a.txt"));
        } else {
            // Its application was still reading it, say.
            desk.embedded(new, EmbedNews::Ended("Not now.".to_owned()));
            assert_eq!(desk.other_than(&[id]), None);
            assert_eq!(desk.seen(id).status, "“a.txt” stays where it was: Not now.");
            assert_eq!(desk.tabs(id).len(), 2);
        }
    }
}

#[test]
fn a_document_of_an_older_application_stays() {
    let mut desk = Desk::with_editor(&["a.txt"]);
    // It says nothing of what was added since, as those did that were built before views could move.
    fs::write(desk.root.join("note.knows"), "").expect("written");
    let id = desk.with_document();
    let drag = desk.pull(id);
    desk.end_drag(drag, DragEnd::Nowhere);
    desk.wait("the new window goes again", |desk| {
        desk.program.hear_embeds(&mut desk.quoin).expect("no error");
        desk.program.windows().len() == 1
    });
    assert_eq!((desk.tabs(id).len(), desk.is_embedded(id)), (2, true));
    let said = desk.seen(id).status;
    assert!(said.starts_with("“a.txt” stays where it was: "), "{said}");
}

#[test]
fn a_document_goes_only_as_what_it_is() {
    let mut desk = Desk::with_editor(&["a.txt"]);
    let id = desk.with_document();
    // Alone in its window it has one of its own, and dropped there it stays.
    let drag = desk.pull(id);
    let bytes = desk.tab_for(drag, 1, true);
    assert!(desk.drop_tab(id, FILES_AT, bytes.clone()));
    desk.end_drag(drag, DragEnd::Dropped(Action::Move));
    assert_eq!((desk.tabs(id).len(), desk.is_embedded(id)), (2, true));

    // An application that isn't installed here. Any program can drop such a text.
    let strange = String::from_utf8(bytes)
        .expect("text")
        .replace("\nby org.example.Editor ", "\nby stranger ");
    let other = desk.open(".");
    assert!(desk.drop_tab(other, FILES_AT, strange.into_bytes()));
    assert_eq!(desk.tabs(other).len(), 1);
    assert_eq!(desk.seen(other).status, "“stranger” isn't installed to show files in tabs");

    // When its application has ended there is nothing to move, and a folder would be another tab.
    desk.let_go(|desk| !desk.is_embedded(id));
    for end in [DragEnd::Dropped(Action::Move), DragEnd::Nowhere] {
        let drag = desk.pull(id);
        let asked = desk.program.drag_wanted(&mut desk.quoin, drag, 7, TAB.to_owned(), true);
        asked.expect("no error");
        assert_eq!(desk.given(7), None);
        desk.end_drag(drag, end);
        assert_eq!((desk.tabs(id).len(), desk.program.windows().len()), (2, 2));
        let said = "Open “a.txt” again first: nothing shows it that could move";
        assert_eq!(desk.seen(id).status, said);
    }
}

#[test]
fn a_window_outlives_a_document_that_left_while_it_was_closed() {
    let mut desk = Desk::with_editor(&["a.txt"]);
    let id = desk.with_document();
    let documents = [(id, desk.seen(id).tab)].into();
    desk.embedded(id, EmbedNews::Moved);
    assert_eq!(desk.tabs(id).len(), 1);
    let then = Then::Leave(After::Close);
    desk.tell(Message::DocumentsClosed { window: id, documents, stays: None, then });
    assert!(desk.program.is_open(id), "the tab that is left is another");
}
