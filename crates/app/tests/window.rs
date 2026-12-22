//! The window without a display: real folders and threads, and events as the toolkit has them.
//! The scenarios are those of the C version's tests/test-window.c.
#![expect(clippy::expect_used, reason = "a failure here is a failed test")]

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use app::{Clock, Icons, Message, News, Quoin, Seen, Setup};
use base::lock;
use client::{Machines, Ssh, Times};
use desktop::{Folders, load_config, load_types};
use logic::Place;
use paranoid_ui::theme::CLASSIC;
use paranoid_ui::{
    Canvas, ClipboardAsk, Desktop, Event, FontFiles, Fonts, Key, Modifiers, MouseButton, Offer,
    Order, Point, Program, Proxy, Size, TextSize, WindowId,
};
use view::{Item, Update};

/// So that tests in one process don't share a folder.
static MADE: AtomicU32 = AtomicU32::new(0);

const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const CTRL: Modifiers = Modifiers { ctrl: true, ..PLAIN };
const ALT: Modifiers = Modifiers { alt: true, ..PLAIN };
const SIZE: Size = Size::new(700, 440);
/// How long something may take that happens on other threads.
const PATIENCE: Duration = Duration::from_secs(10);

struct Desk {
    root: PathBuf,
    program: Program<Message>,
    quoin: Quoin,
    canvas: Canvas,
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
    let script = "#!/bin/sh\nprintf '%s\\n' \"$DESKTOP_STARTUP_ID\" \"$@\" > \"$0.new\"\n\
                  mv \"$0.new\" \"$0.ran\"\n";
    fs::write(&note, script).expect("written");
    fs::set_permissions(&note, PermissionsExt::from_mode(0o755)).expect("ours");
    let app =
        format!("[Desktop Entry]\nType=Application\nName=Viewer\nExec={} %F\n", note.display());
    fs::write(share.join("applications/viewer.desktop"), app).expect("written");
    let defaults = "[Default Applications]\ntext/plain=viewer.desktop\n";
    fs::write(root.join("home/.config/mimeapps.list"), defaults).expect("written");
    fs::write(root.join("home/.config/quoin/quoin.conf"), config).expect("written");
}

impl Desk {
    fn new(names: &[&str]) -> Self {
        Self::with_config(names, "")
    }

    fn with_config(names: &[&str], config: &str) -> Self {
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
        let icons = Icons::new("hicolor", &folders, Arc::clone(&types), tell).expect("a thread");
        let icons = Arc::new(icons);
        let ssh = Ssh { command: vec!["false".into()], serve: None, build: "b".to_owned() };
        let machines = Arc::new(Machines::new(ssh, Times::default(), |_, _| {}));
        let started = Instant::now();
        let clock = Clock::new(move || started.elapsed());
        let setup = Setup { folders, config, types, icons, machines, clock };
        let canvas = Canvas::new(SIZE).expect("a canvas");
        Self { root, program, quoin: Quoin::new(setup), canvas }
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
    }

    #[track_caller]
    fn wait(&mut self, what: &str, mut is_so: impl FnMut(&mut Self) -> bool) {
        let start = Instant::now();
        loop {
            self.step();
            if is_so(self) {
                return;
            }
            assert!(start.elapsed() < PATIENCE, "waited in vain: {what}");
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
        let mut offers = self.program.take_orders().into_iter().filter_map(|order| {
            if let Order::Clipboard(_, ClipboardAsk::Offer(_, offer)) = order {
                Some(offer)
            } else {
                None
            }
        });
        offers.next_back().expect("an offer")
    }

    /// Gives a token to the application that waits for one, and says what it was started with.
    fn launched(&mut self) -> Vec<String> {
        let mut orders = self.program.take_orders().into_iter();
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
    // The folders have windows of their own, and this one stays.
    assert_eq!(desk.program.windows().len(), 3);
    assert_eq!(desk.seen(id).place, desk.place("."));
}

#[test]
fn what_cannot_be_opened_is_said() {
    let mut desk = Desk::new(&["what.unknown"]);
    let id = desk.open(".");
    desk.key(id, Key::Char('a'), CTRL);
    desk.key(id, Key::Enter, PLAIN);
    assert!(desk.seen(id).status.starts_with("Open: "), "{:?}", desk.seen(id));
    // Until something else is done.
    desk.key(id, Key::Down, PLAIN);
    assert!(desk.seen(id).status.starts_with("what.unknown  5 bytes"), "{:?}", desk.seen(id));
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
        if let Some(folder) = std::env::var_os("QUOIN_PICTURES") {
            let file = Path::new(&folder).join(format!("{name}.ppm"));
            fs::write(file, desk.canvas.to_ppm()).expect("written");
        }
    }
}
