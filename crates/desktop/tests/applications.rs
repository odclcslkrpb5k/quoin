//! Applications: the same answers as GIO's, for made-up desktops, and how one is started.
#![expect(
    clippy::expect_used,
    clippy::arithmetic_side_effects,
    reason = "a failure here is a failed test"
)]

use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use desktop::{Applications, Folders, Launch};

/// How many desktops are made up.
const ROUNDS: u64 = 40;
const TYPES: [&str; 8] = [
    "text/plain",
    "text/x-csrc",
    "text/x-chdr",
    "image/png",
    "application/x-old",
    "application/x-new",
    "application/zip",
    "x-scheme-handler/odd",
];

/// Numbers that only look random, the same in every run.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, end: usize) -> usize {
        // Knuth's MMIX generator.
        self.0 =
            self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).expect("31 bits") % end
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
}

/// Folders that were made, so that each has a name of its own.
static MADE: AtomicU32 = AtomicU32::new(0);

/// A desktop's files, deleted at the end.
struct Made {
    root: PathBuf,
}

impl Drop for Made {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.root).unwrap_or_default();
    }
}

impl Made {
    fn new() -> Self {
        let number = MADE.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("quoin-desktop-{}-{number}", std::process::id()));
        std::fs::create_dir_all(&root).expect("a folder");
        Self { root }
    }

    fn put(&self, name: &str, text: &str) {
        let path = self.root.join(name);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("made");
        std::fs::write(path, text).expect("written");
    }

    fn environment(&self) -> Vec<(&'static str, OsString)> {
        let at = |name: &str| self.root.join(name).into_os_string();
        let mut data = at("sys1");
        data.push(":");
        data.push(at("sys2"));
        vec![
            ("HOME", at("home")),
            ("XDG_CONFIG_HOME", at("config")),
            ("XDG_DATA_HOME", at("data")),
            ("XDG_CONFIG_DIRS", at("etc")),
            ("XDG_DATA_DIRS", data),
            ("XDG_CURRENT_DESKTOP", "XFCE:Odd".into()),
            ("PATH", "/usr/bin:/bin".into()),
            ("LANG", "C.UTF-8".into()),
        ]
    }

    fn folders(&self) -> Folders {
        let all = self.environment();
        let get = |name: &str| {
            all.iter().find(|(known, _)| *known == name).map(|(_, value)| value.clone())
        };
        Folders::from_environment(&get).expect("a home")
    }

    fn applications(&self) -> Applications {
        Applications::load(&self.folders())
    }

    /// What GIO says: the default, and the recommended ones.
    fn gio(&self, name: &str) -> (Option<String>, Vec<String>) {
        let mut gio = Command::new("gio");
        gio.args(["mime", name]).env_clear().envs(self.environment());
        let out = gio.output().expect("gio runs");
        let text = String::from_utf8(out.stdout).expect("text");
        let first = text.lines().next().expect("a line");
        let default = first.rsplit_once(": ").map(|(_, id)| id.to_owned());
        let recommended = text.split_once("Recommended applications:");
        let recommended = recommended.map_or("", |(_, after)| after).lines();
        let recommended = recommended.map(|line| line.trim().to_owned());
        (default, recommended.filter(|line| !line.is_empty()).collect())
    }
}

fn list(numbers: &mut Numbers, group: &str, out: &mut String) {
    writeln!(out, "[{group}]").expect("room");
    for name in TYPES {
        if numbers.one_in(4) {
            let ids: Vec<String> =
                (0..=numbers.below(2)).map(|_| format!("{}.desktop", numbers.below(12))).collect();
            let ids = ids.join(";");
            writeln!(out, "{name}={ids}").expect("room");
        }
    }
}

fn make_up(numbers: &mut Numbers) -> Made {
    let made = Made::new();
    made.put("sys2/mime/aliases", "application/x-old application/x-new\n");
    made.put(
        "sys2/mime/subclasses",
        "text/x-csrc text/plain\ntext/x-chdr text/x-csrc\napplication/x-new application/zip\n",
    );
    made.put("sys2/mime/globs2", "50:text/plain:*.txt\n");
    for folder in ["data", "sys1", "sys2"] {
        for _ in 0..5 {
            let id = numbers.below(12);
            let mut text = format!("[Desktop Entry]\nType=Application\nName=App {id}\n");
            text.push_str(if numbers.one_in(6) { "Exec=not-there %f\n" } else { "Exec=true %f\n" });
            for odd in ["TryExec=not-there\n", "Hidden=true\n", "NoDisplay=true\n"] {
                text.push_str(if numbers.one_in(6) { odd } else { "" });
            }
            made.put(&format!("{folder}/applications/{id}.desktop"), &text);
        }
        let mut collected = String::new();
        list(numbers, "MIME Cache", &mut collected);
        made.put(&format!("{folder}/applications/mimeinfo.cache"), &collected);
    }
    for file in [
        "config/mimeapps.list",
        "config/xfce-mimeapps.list",
        "etc/odd-mimeapps.list",
        "etc/mimeapps.list",
        "data/applications/mimeapps.list",
        "sys1/applications/mimeapps.list",
        "sys2/applications/defaults.list",
        "sys2/applications/xfce-mimeapps.list",
    ] {
        if numbers.one_in(2) {
            continue;
        }
        let mut text = String::new();
        list(numbers, "Default Applications", &mut text);
        list(numbers, "Added Associations", &mut text);
        list(numbers, "Removed Associations", &mut text);
        made.put(file, &text);
    }
    made
}

#[test]
fn it_answers_what_gio_does() {
    for round in 0..ROUNDS {
        let made = make_up(&mut Numbers(round));
        let ours = made.applications();
        for name in TYPES {
            let (default, recommended) = made.gio(name);
            let own = ours.default_for(name).map(|app| app.id.clone());
            assert_eq!(own, default, "round {round}, what opens {name}");
            let own = ours.recommended_for(name).into_iter().map(|app| app.id.clone());
            assert_eq!(own.collect::<Vec<_>>(), recommended, "round {round}, those for {name}");
        }
    }
}

#[test]
fn gio_sees_what_was_chosen() {
    let made = Made::new();
    made.put("sys2/mime/aliases", "application/x-old application/x-new\n");
    made.put(
        "data/applications/mine.desktop",
        "[Desktop Entry]\nType=Application\nName=Mine\nExec=true\n",
    );
    made.put(
        "data/applications/other.desktop",
        "[Desktop Entry]\nType=Application\nName=Other\nExec=true\n",
    );
    let ours = made.applications();
    let app = |id: &str| ours.get(id).expect("it is there");
    ours.choose(&app("mine.desktop"), "application/x-old", true).expect("chosen");
    ours.choose(&app("other.desktop"), "application/x-old", false).expect("chosen");
    let (default, recommended) = made.gio("application/x-old");
    assert_eq!(default.as_deref(), Some("mine.desktop"));
    assert!(recommended.contains(&"other.desktop".to_owned()));
    let again = made.applications();
    assert_eq!(again.default_for("application/x-new").expect("one").id, "mine.desktop");
    assert_eq!(again.recommended_for("application/x-new")[0].id, "other.desktop");
}

fn commands(made: &Made, exec: &str, files: &[&str]) -> Vec<Vec<String>> {
    let text = format!(
        "[Desktop Entry]\nType=Application\nName=An App\nName[de]=Eine\nIcon=pic\nExec={exec}\n"
    );
    made.put("data/applications/x.desktop", &text);
    let files: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
    let apps = made.applications();
    let launches = apps.get("x.desktop").expect("it is there").launches(&files);
    let words = |launch: Launch| {
        launch.command.into_iter().map(|word| word.into_string().expect("text")).collect()
    };
    launches.into_iter().map(words).collect()
}

#[test]
fn an_application_gets_its_files_as_it_wants_them() {
    let made = Made::new();
    let files = ["/a b", "/-x;$(c)"];
    assert_eq!(commands(&made, "true %F", &files), [["true", "/a b", "/-x;$(c)"]]);
    assert_eq!(commands(&made, "true %f", &files), [["true", "/a b"], ["true", "/-x;$(c)"]]);
    assert_eq!(commands(&made, "true %U", &files[..1]), [["true", "file:///a%20b"]]);
    assert_eq!(commands(&made, "true --in=%f", &files[..1]), [["true", "--in=/a b"]]);
    // It says that it takes none, but was chosen for them.
    assert_eq!(commands(&made, "true", &files), [["true", "/a b"], ["true", "/-x;$(c)"]]);
    assert_eq!(
        commands(&made, "true %i -t %c %d \"a  b\" 100%%", &[]),
        [["true", "--icon", "pic", "-t", "An App", "a  b", "100%"]]
    );
    assert_eq!(commands(&made, "true %F", &[]), [["true"]]);
    // A script for a shell gets each value as one word of that, whatever is in the name.
    let script = |files: &[&str]| commands(&made, r#"sh -c "printf %%s %f""#, files);
    assert_eq!(script(&["/a'b"]), [["sh", "-c", r"printf %s '/a'\''b'"]]);
    let name = "/a 'b'\"$(touch x)`y`\\";
    let [command] = script(&[name]).try_into().expect("one command");
    let said = std::process::Command::new("sh").args(&command[1..]).output().expect("a shell");
    assert_eq!(said.stdout, name.as_bytes());
    assert_eq!(script(&[]), [["sh", "-c", "printf %s "]]);
}

#[test]
fn only_what_is_there_and_wanted_is_offered() {
    let made = Made::new();
    let put = |id: &str, more: &str| {
        let text = format!("[Desktop Entry]\nType=Application\nName={id}\nExec=true\n{more}\n");
        made.put(&format!("sys1/applications/{id}.desktop"), &text);
    };
    put("b", "");
    put("A", "OnlyShowIn=XFCE;");
    put("other", "OnlyShowIn=GNOME;");
    put("not", "NotShowIn=Odd;");
    put("quiet", "NoDisplay=true");
    put("sub/c", "");
    made.put(
        "sys2/applications/b.desktop",
        "[Desktop Entry]\nType=Application\nName=hidden\nExec=true\n",
    );
    let apps = made.applications();
    let shown: Vec<String> = apps.shown().iter().map(|app| app.id.clone()).collect();
    assert_eq!(shown, ["A.desktop", "b.desktop", "sub-c.desktop"]);
    assert_eq!(apps.get("b.desktop").expect("it").name, "b", "the first folder's counts");
}

#[test]
fn icons_come_from_the_nearest_size_and_theme() {
    let made = Made::new();
    let index = |inherits: &str| {
        format!(
            "[Icon Theme]\nName=x\nInherits={inherits}\nDirectories=16/a,48/a,any/a,../out\n\
             [16/a]\nSize=16\nType=Fixed\n[48/a]\nSize=48\n[any/a]\nSize=64\nType=Scalable\nMinSize=60\nMaxSize=256\n\
             [../out]\nSize=16\n"
        )
    };
    made.put("data/icons/Mine/index.theme", &index("hicolor,Parent"));
    made.put("sys1/icons/Parent/index.theme", &index("Mine"));
    made.put("sys1/icons/hicolor/index.theme", &index(""));
    for file in [
        "data/icons/Mine/16/a/one.png",
        "sys2/icons/Mine/48/a/one.png",
        "data/icons/Mine/any/a/two.png",
        "sys1/icons/Parent/16/a/three.png",
        "sys1/icons/hicolor/16/a/three.png",
        "sys1/icons/hicolor/16/a/four.png",
        "sys1/icons/Parent/16/a/vector.svg",
        "data/icons/loose.png",
        "data/out/secret.png",
    ] {
        made.put(file, "");
    }
    let theme = desktop::IconTheme::load("Mine", &made.folders());
    let find = |names: &[&str], size: u32| {
        let found = theme.find(names, size)?;
        Some(found.strip_prefix(&made.root).expect("inside").to_str().expect("text").to_owned())
    };
    assert_eq!(find(&["one"], 16).as_deref(), Some("data/icons/Mine/16/a/one.png"));
    assert_eq!(find(&["one"], 49).as_deref(), Some("sys2/icons/Mine/48/a/one.png"));
    assert_eq!(find(&["one"], 300).as_deref(), Some("sys2/icons/Mine/48/a/one.png"));
    assert_eq!(find(&["three"], 16).as_deref(), Some("sys1/icons/Parent/16/a/three.png"));
    assert_eq!(
        find(&["four", "two"], 16).as_deref(),
        Some("data/icons/Mine/any/a/two.png"),
        "its theme first"
    );
    assert_eq!(find(&["vector", "four"], 16).as_deref(), Some("sys1/icons/hicolor/16/a/four.png"));
    assert_eq!(find(&["loose"], 16).as_deref(), Some("data/icons/loose.png"));
    assert_eq!(find(&["secret", "../out/secret", "none"], 16), None);
    let one = made.root.join("data/icons/loose.png");
    assert_eq!(theme.find_for_app(one.to_str().expect("text"), 16).as_deref(), Some(one.as_path()));
    assert_eq!(theme.find_for_app("/not/there.png", 16), None);
    assert!(theme.find_for_app("four.png", 16).is_some());
}

#[test]
fn the_theme_is_the_one_that_gtk_was_told() {
    let made = Made::new();
    let chosen = || desktop::IconTheme::chosen(&made.folders());
    assert_eq!(chosen(), None);
    let settings = |name: &str| {
        let text = format!("[Settings]\ngtk-icon-theme-name = {name}\n");
        made.put("config/gtk-3.0/settings.ini", &text);
    };
    settings("Mine");
    assert_eq!(chosen().as_deref(), Some("Mine"));
    for wrong in ["", "..", "../out", "a/b"] {
        settings(wrong);
        assert_eq!(chosen(), None, "{wrong:?}");
    }
}

#[test]
fn quoins_own_files_are_read_and_written() {
    use logic::{Place, ViewKind};
    let made = Made::new();
    let folders = made.folders();
    let (config, wrong) = desktop::load_config(&folders);
    assert_eq!(wrong, Vec::<String>::new());
    made.put("config/quoin/quoin.conf", "[Types]\nodd=text/x-odd\n[Oops]\n");
    assert_eq!(desktop::load_config(&folders).1, ["unknown section [Oops]"]);
    made.put("data/mime/globs2", "50:text/x-first:*.odd\n");
    made.put("sys1/mime/globs2", "50:text/x-second:*.odd\n50:image/x-own:*.pic\n");
    made.put("sys1/mime/generic-icons", "image/x-own:own-icon\n");
    let types = desktop::load_types(&folders, &config);
    let of = |name: &str| types.of(name.as_ref(), base::EntryKind::File, false);
    assert_eq!(types.name(of("a.odd")), "text/x-first");
    assert_eq!(types.generic_icon(of("a.pic")), "own-icon");

    let place = |path: &str| Place::here(Path::new(path)).expect("a place");
    let mut views = desktop::load_views(&folders).expect("none yet");
    let mut other = views.clone();
    desktop::save_view(&folders, &mut views, &place("/a"), Some(ViewKind::Icons)).expect("saved");
    desktop::save_view(&folders, &mut other, &place("/b"), Some(ViewKind::Compact)).expect("saved");
    let now = desktop::load_views(&folders).expect("both");
    assert_eq!(now.get(&place("/a")), Some(ViewKind::Icons), "another window's isn't lost");
    assert_eq!(now.get(&place("/b")), Some(ViewKind::Compact));
}

#[test]
fn a_text_is_a_plain_text_in_the_end() {
    let made = Made::new();
    let lists = "text/x-chdr text/x-csrc\ntext/x-csrc text/plain\napplication/x-sh text/x-script\n";
    made.put("sys1/mime/subclasses", lists);
    let apps = made.applications();
    assert_eq!(apps.kinds("text/x-chdr"), ["text/x-chdr", "text/x-csrc", "text/plain"]);
    assert_eq!(apps.kinds("text/x-unheard"), ["text/x-unheard", "text/plain"]);
    assert_eq!(apps.kinds("text/plain"), ["text/plain"]);
    assert_eq!(apps.kinds("application/x-sh"), ["application/x-sh", "text/x-script"]);
    assert_eq!(apps.kinds("image/png"), ["image/png"]);
}
