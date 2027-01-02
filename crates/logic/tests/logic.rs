//! The C version's cases for the same rules, and what must hold for any input. What the C version
//! makes of thousands of others is compared by tests/programs/logic.py.

#![expect(clippy::expect_used, reason = "a test's own helpers may fail the test")]

use std::cmp::Ordering;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::{Path, PathBuf};

use base::{Entry, EntryKind};
use logic::{
    Address, Clip, Command, Config, HISTORY_MAX, Host, Item, ItemKind, KeyFile, MenuEntry, MenuOn,
    MovedDocument, MovedTab, Opening, Pick, Place, Placeholder, SortBy, Start, TypeId, TypeTable,
    TypeTableBuilder, ViewKind, Views, clip_url, common_type, format_gnome, format_moved_tab,
    format_places, format_uri_list, menu_entries, name_for_url, natural_compare, natural_start,
    parse_gnome, parse_moved_tab, parse_places, parse_selects, parse_uri_list, pick_target,
    sort_key, ssh_hosts,
};
use proptest::prelude::*;

fn order(a: &str, b: &str) -> Ordering {
    natural_compare(sort_key(a).as_bytes(), sort_key(b).as_bytes())
}

#[test]
fn names_sort_as_people_expect() {
    for (first, second) in [
        ("file2", "file10"),
        ("a1b2", "a1b10"),
        ("99999999999999999999999", "100000000000000000000000"),
        ("v1.9", "v1.10"),
        ("file1", "file01"),
        ("file01", "file2"),
        ("x01y2", "x1y03"),
        ("0", "00"),
        ("apple", "Banana"),
        ("Apple", "banana"),
        ("e", "é"),
        ("é", "f"),
        ("z", "ж"),
        ("", "a"),
        ("a", "a1"),
        ("a-1", "a1"),
        ("a1", "a_1"),
        ("a9", "a:"),
    ] {
        assert_eq!(order(first, second), Ordering::Less, "{first} before {second}");
        assert_eq!(order(second, first), Ordering::Greater, "{second} after {first}");
    }
    for (one, other) in [("README", "readme"), ("ÉCOLE", "école"), ("caf\u{e9}", "cafe\u{301}")] {
        assert_eq!(order(one, other), Ordering::Equal, "{one} and {other}");
    }
}

proptest! {
    #[test]
    fn a_beginning_never_says_otherwise(
        a in "[aé_]{0,16}(0{0,2}[0-9]{0,17}|1{250,260})[a1/~]{0,3}",
        b in "[aé_]{0,16}(0{0,2}[0-9]{0,17}|1{250,260})[a1/~]{0,3}",
    ) {
        let [a, b] = [a, b].map(String::into_bytes);
        let starts = natural_start(&a).cmp(&natural_start(&b));
        prop_assert!(starts.is_eq() || starts == natural_compare(&a, &b));
        // The same with one byte more.
        let longer = [a.as_slice(), &b].concat();
        let starts = natural_start(&a).cmp(&natural_start(&longer));
        prop_assert!(starts.is_eq() || starts == natural_compare(&a, &longer));
    }

    #[test]
    fn the_order_is_one(names in proptest::array::uniform3("[aAb01é.-]{0,6}")) {
        let [a, b, c] = &names;
        prop_assert_eq!(order(a, b), order(b, a).reverse());
        if order(a, b).is_le() && order(b, c).is_le() {
            prop_assert!(order(a, c).is_le());
        }
    }
}

fn here(path: &str) -> Option<Place> {
    Place::here(Path::new(path))
}

fn there(host: &str, path: &str) -> Option<Place> {
    Place::there(&Host::new(host)?, Path::new(path))
}

fn text_of(place: Option<Place>) -> Option<String> {
    place.map(|place| place.to_string())
}

#[test]
fn places_are_tidy_and_stay_on_their_machine() {
    let is = |place, wanted: &str| assert_eq!(text_of(place).as_deref(), Some(wanted));
    is(here("/a//b/./c/../d/"), "/a/b/d");
    is(here("//a"), "/a");
    is(here("/../.."), "/");
    is(there("ws", "/a/../b"), "ws:/b");
    is(there("ws", "/a").and_then(|a| a.join(Path::new("../e"))), "ws:/e");
    is(there("ws", "/a").and_then(|a| a.child(OsStr::new("c d")).ok()), "ws:/a/c d");
    is(there("ws", "/a").map(|a| a.parent().parent()), "ws:/");
    for bad in ["", "a", "./a", "/a\0b"] {
        assert_eq!(here(bad), None, "{bad:?}");
    }
    for bad in ["", ".", "..", "a/b"] {
        assert!(here("/").is_some_and(|root| root.child(OsStr::new(bad)).is_err()), "{bad:?}");
    }
    assert_eq!(here("/").map(|root| root.shown_name()).as_deref(), Some("/"));
}

#[test]
fn the_same_path_on_two_machines_is_two_places() {
    let same = "/home/u/x";
    let (mine, theirs) = (here(same), there("ws", same));
    assert_ne!(mine, theirs);
    assert_ne!(theirs, there("ws2", same));
    assert_eq!(theirs, there("ws", same));
    assert_eq!(mine.as_ref().and_then(Place::as_local), Some(Path::new(same)));
    assert_eq!(theirs.as_ref().map(Place::as_local), Some(None));

    let is_in = |a: Option<Place>, b: Option<Place>| {
        a.zip(b).map(|(a, b)| (a.is_under(&b), a.is_child_of(&b)))
    };
    assert_eq!(is_in(here("/m/a/b"), here("/m/a")), Some((true, true)));
    assert_eq!(is_in(here("/m/ab"), here("/m/a")), Some((false, false)));
    assert_eq!(is_in(here("/m/a/b"), here("/")), Some((true, false)));
    assert_eq!(is_in(here("/"), here("/")), Some((true, false)));
    assert_eq!(is_in(there("ws", "/m/a"), here("/m")), Some((false, false)));
    assert_eq!(is_in(there("ws", "/m/a"), there("ws", "/m")), Some((true, true)));
}

#[test]
fn an_address_is_read_as_scp_reads_it() {
    for (text, host, start, path) in [
        ("/srv/x", None, Start::Root, "/srv/x"),
        ("~", None, Start::Home, ""),
        ("~/notes", None, Start::Home, "notes"),
        ("./a:b", None, Start::Current, "./a:b"),
        ("dir/a:b", None, Start::Current, "dir/a:b"),
        ("~user", None, Start::Current, "~user"),
        ("ws1:/srv/x", Some("ws1"), Start::Root, "/srv/x"),
        ("ws1:", Some("ws1"), Start::Home, ""),
        ("ws1:notes", Some("ws1"), Start::Home, "notes"),
        ("ws1:~/notes", Some("ws1"), Start::Home, "notes"),
        ("[::1]:/x", Some("[::1]"), Start::Root, "/x"),
    ] {
        let wanted = Address { host: host.and_then(Host::new), start, path: path.into() };
        assert_eq!(Address::parse(OsStr::new(text)), Some(wanted), "{text}");
    }
    // What ssh would read as an option runs a command.
    for bad in ["", "-oProxyCommand=x:/", "a b:/x", "ws;id:/x", ":/x"] {
        assert_eq!(Address::parse(OsStr::new(bad)), None, "{bad}");
    }
    assert_eq!(Host::new("-ws"), None);
    assert_eq!(Host::new(&"x".repeat(256)), None);
}

fn selected(args: &[&str]) -> Option<String> {
    let args: Vec<_> = args.iter().map(OsString::from).collect();
    let folders = parse_selects(&args, &here("/home/me")?, "this-one").ok()?;
    let line = |select: logic::Select| {
        let names: Vec<_> =
            select.names.iter().map(|name| format!(" {}", name.display())).collect();
        format!("{}:{}", select.folder, names.concat())
    };
    Some(folders.into_iter().map(line).collect::<Vec<_>>().join(" | "))
}

#[test]
fn what_to_select_is_grouped_by_folder() {
    let is = |args: &[&str], wanted: &str| assert_eq!(selected(args).as_deref(), Some(wanted));
    is(&["/tmp/b", "/etc/x", "/tmp/a"], "/tmp: b a | /etc: x");
    is(&["notes.txt", "src/../x", "./y/"], "/home/me: notes.txt x y");
    is(&["/tmp/a", "/tmp//a", "/tmp/./a"], "/tmp: a");
    is(&["/", "/tmp"], "/: tmp");
    is(&["file:///tmp/My%20File.txt", "file://localhost/tmp/b"], "/tmp: My File.txt b");
    is(&["file://This-One/tmp/d", "fileish"], "/tmp: d | /home/me: fileish");
    for bad in ["", "file://otherhost/tmp/x", "file:relative", "file:///tmp/%00x"] {
        assert_eq!(selected(&["/tmp/ok", bad]), None, "{bad}");
    }
}

/// Everything that a template may have in one place or another.
const ALL: [Placeholder; 4] =
    [Placeholder::Folder, Placeholder::File, Placeholder::Files, Placeholder::Run];

fn runs(template: &str, files: &[&str]) -> Option<String> {
    let command = Command::parse(template, &ALL).ok()?;
    let files: Vec<_> = files.iter().map(PathBuf::from).collect();
    let runs = command.for_files(Path::new("/a dir"), &files);
    let words = |run: Vec<OsString>| run.join(OsStr::new("|")).display().to_string();
    Some(runs.into_iter().map(words).collect::<Vec<_>>().join(" & "))
}

#[test]
fn a_name_never_becomes_more_than_one_argument() {
    let is = |template, files: &[&str], wanted: &str| {
        assert_eq!(runs(template, files).as_deref(), Some(wanted), "{template}");
    };
    is("st --dir=%d", &[], "st|--dir=/a dir");
    is("x %f --end", &["/x/a b", "/x/-rf"], "x|/x/a b|--end & x|/x/-rf|--end");
    is("x %F --end", &["/x/$(reboot)", "/x/;"], "x|/x/$(reboot)|/x/;|--end");
    is("x %F", &[], "x");
    is("echo 100%% '%d'", &[], "echo|100%|/a dir");
    is("echo a;b $(x) | y", &[], "echo|a;b|$(x)|||y");
    let words = [OsString::from("python3"), OsString::from("/x/my script")];
    let command = Command::parse("term -x %c", &ALL);
    assert_eq!(
        command.map(|command| command.around(Path::new("/"), &words)),
        Ok(["term", "-x", "python3", "/x/my script"].map(OsString::from).to_vec())
    );
}

#[test]
fn a_template_that_is_wrong_is_refused() {
    for bad in [
        "",
        "# x",
        "\"\" arg",
        "tool 'open",
        "tool \"open",
        "tool \\",
        "tool %x",
        "tool %",
        "%d/tool",
        "tool --files=%F",
        "tool x%c",
        "tool %f %F",
    ] {
        assert!(Command::parse(bad, &ALL).is_err(), "{bad}");
    }
    assert!(Command::parse("tool %f", &[Placeholder::Folder]).is_err());
    // The built-in ones are what they say.
    let built_in = Config::default();
    for command in [built_in.terminal, built_in.terminal_run] {
        assert_eq!(Command::parse(command.template(), &ALL), Ok(command));
    }
}

fn types(globs: &str, icons: &str) -> TypeTable {
    let mut builder = TypeTableBuilder::new();
    builder.add_globs(globs.as_bytes());
    builder.add_generic_icons(icons.as_bytes());
    builder.finish()
}

#[test]
fn types_go_by_the_longest_extension() {
    let table = types(
        "# comment\n50:application/gzip:*.gz\n50:application/x-tgz:*.tar.gz\n50:text/x-csrc:*.c\n\
         50:text/x-c++src:*.C:cs\n60:a/heavy:*.w\n50:a/light:*.w\n50:a/first:*.t\n50:a/second:*.t\n\
         50:text/x-makefile:Makefile\nbroken\n",
        "application/gzip:package-x-generic\n",
    );
    let name = |file: &str| table.name(table.of(OsStr::new(file), EntryKind::File, false));
    for (file, wanted) in [
        ("a.gz", "application/gzip"),
        ("A.GZ", "application/gzip"),
        ("a.tar.gz", "application/x-tgz"),
        ("a.b.gz", "application/gzip"),
        ("a.c", "text/x-csrc"),
        ("a.C", "text/x-c++src"),
        ("a.w", "a/heavy"),
        ("a.t", "a/first"),
        (".gz", "application/octet-stream"),
        ("gz", "application/octet-stream"),
        ("a.gz.", "application/octet-stream"),
        ("Makefile", "application/octet-stream"),
        ("", "application/octet-stream"),
    ] {
        assert_eq!(name(file), wanted, "{file}");
    }
    let gz = table.of(OsStr::new("a.gz"), EntryKind::File, true);
    assert_eq!((table.icon(gz), table.generic_icon(gz)), ("application-gzip", "package-x-generic"));
    let c = table.of(OsStr::new("a.c"), EntryKind::File, true);
    assert_eq!(table.generic_icon(c), "text-x-generic");
    assert_eq!(table.of(OsStr::new("run"), EntryKind::File, true), TypeId::EXECUTABLE);
    assert_eq!(table.of(OsStr::new("a.gz"), EntryKind::Folder, false), TypeId::FOLDER);
    assert_eq!(table.name(TypeId::FOLDER), "inode/directory");
    assert_eq!(table.generic_icon(TypeId::FOLDER), "folder");
}

#[test]
fn files_come_through_the_clipboard_whole() {
    let raw = OsString::from_vec(b"/home/u/\xff\xfe raw".to_vec());
    let items = vec![PathBuf::from("/home/u/a b.txt"), raw.into(), PathBuf::from("/x/%25#?")];
    for is_cut in [false, true] {
        let clip = Clip { is_cut, items: items.clone() };
        assert_eq!(parse_gnome(format_gnome(&clip).as_bytes()), clip);
    }
    assert_eq!(parse_uri_list(format_uri_list(&items).as_bytes()), items);
}

#[test]
fn only_files_here_are_taken_from_others() {
    let data = b"# from a browser\r\nhttp://example.com/\r\nfile:///ok\r\nnot a uri\r\n\
        file://remotehost/x\r\nfile:///also%20ok\r\nfile:///a%2Fb\r\nfile:///a%00\r\n";
    assert_eq!(parse_uri_list(data), [PathBuf::from("/ok"), PathBuf::from("/also ok")]);
}

#[test]
fn places_come_through_and_nothing_hostile_does() {
    let odd = PathBuf::from(OsString::from_vec(b"/caf\xe9".to_vec()));
    let elsewhere = Host::new("[::1]").and_then(|host| Place::there(&host, &odd));
    let items: Vec<_> = [here("/home/u/a b\tc\nd%"), there("ws1", "/srv/x"), elsewhere]
        .into_iter()
        .flatten()
        .collect();
    assert_eq!(items.len(), 3);
    let clip = Clip { is_cut: true, items };
    assert_eq!(parse_places(format_places(&clip).as_bytes()), clip);

    let hostile = b"copy\n-oProxyCommand=x\t/a\nws1\t/b%00c\nws1\trelative\n\t/ok\nnotab\n";
    let got = parse_places(hostile);
    assert_eq!((got.is_cut, got.items), (false, here("/ok").into_iter().collect()));
    assert_eq!(parse_places(b"paste\n\t/a").items, []);
}

#[test]
fn a_tab_comes_through_whole_or_not_at_all() {
    let place = |path| here(path).expect("a place");
    let far = there("ws1", "/srv/a b\nc").expect("a place");
    let tab = MovedTab {
        mark: 0xdead_beef,
        place: place("/home"),
        deep: place("/home/u/x"),
        back: vec![place("/"), far.clone()],
        forward: vec![far],
        document: None,
    };
    let text = format_moved_tab(&tab);
    assert_eq!(parse_moved_tab(text.as_bytes()), Some(tab.clone()));

    let mut long = tab;
    long.back = vec![place("/b"); HISTORY_MAX];
    assert_eq!(parse_moved_tab(format_moved_tab(&long).as_bytes()), Some(long.clone()));
    long.back.push(place("/b"));
    assert_eq!(parse_moved_tab(format_moved_tab(&long).as_bytes()), None, "too much history");

    let start = "00000000deadbeef\nat \t/a\ndeep \t/a/b";
    assert!(parse_moved_tab(start.as_bytes()).is_some());
    for end in ["\n", "\nback", "\nback \trelative", "\nback \t/a%00", "\nback -oX\t/a", "\nx \t/a"]
    {
        assert_eq!(parse_moved_tab(format!("{start}{end}").as_bytes()), None, "{end:?}");
    }
    for bad in [
        "",
        "deadbeef\nat \t/a\ndeep \t/a",
        "00000000deadbeef",
        "00000000deadbeef\nat \t/a",
        "00000000deadbeef\ndeep \t/a\nat \t/a",
        // The deepest folder is somewhere else.
        "00000000deadbeef\nat \t/a\ndeep \t/c",
    ] {
        assert_eq!(parse_moved_tab(bad.as_bytes()), None, "{bad:?}");
    }
}

#[test]
fn a_moved_tab_takes_its_document_along() {
    let place = |path| here(path).expect("a place");
    let ticket = "a1".repeat(32);
    let document = MovedDocument {
        file: place("/a/new\nline %"),
        application: "org.example.Text-Editor_2".to_owned(),
        ticket: ticket.clone(),
    };
    let tab = MovedTab {
        mark: 1,
        place: place("/a"),
        deep: place("/a"),
        back: vec![place("/b")],
        forward: Vec::new(),
        document: Some(document),
    };
    assert_eq!(parse_moved_tab(format_moved_tab(&tab).as_bytes()), Some(tab));

    let start = "00000000deadbeef\nat \t/a\ndeep \t/a";
    let good = format!("{start}\nfile \t/a/b\nby editor {ticket}");
    assert!(parse_moved_tab(good.as_bytes()).is_some());
    for bad in [
        "\nfile \t/a/b".to_owned(),
        format!("\nby editor {ticket}"),
        format!("\nfile -\t/a/b\nby editor {ticket}"),
        format!("\nfile host\t/a/b\nby editor {ticket}"),
        format!("\nfile \t/a/b\nby  {ticket}"),
        // It names an application, and never a program.
        format!("\nfile \t/a/b\nby /bin/sh {ticket}"),
        format!("\nfile \t/a/b\nby {} {ticket}", "x".repeat(256)),
        format!("\nfile \t/a/b\nby editor {ticket}0"),
        format!("\nfile \t/a/b\nby editor {}", "a-".repeat(32)),
        format!("\nfile \t/a/b\nby editor {ticket}\nfile \t/a/b\nby editor {ticket}"),
    ] {
        assert_eq!(parse_moved_tab(format!("{start}{bad}").as_bytes()), None, "{bad:?}");
    }
}

#[test]
fn a_picture_goes_before_text() {
    let is = |targets: &[&str], wanted| assert_eq!(pick_target(targets), wanted, "{targets:?}");
    is(&["TARGETS", "text/html", "image/bmp", "image/png"], Some(Pick::Media("image/png")));
    is(&["image/x-weird", "UTF8_STRING"], Some(Pick::Media("image/x-weird")));
    is(&["TEXT", "audio/ogg"], Some(Pick::Media("audio/ogg")));
    is(&["application/pdf", "STRING"], Some(Pick::Media("application/pdf")));
    is(&["STRING", "UTF8_STRING", "text/html"], Some(Pick::Text("UTF8_STRING")));
    is(&["TARGETS", "TIMESTAMP", "image/", "text/html"], None);
    is(&[], None);
}

#[test]
fn only_one_web_address_is_one() {
    for good in ["https://example.com/a/report.pdf", "HTTP://example.com", "https://a.org/?a=%20"] {
        assert_eq!(clip_url(format!("  {good}\n").as_bytes()), Some(good));
    }
    for bad in [
        "https://example.com/a b",
        "https://a.org/a\nhttps://a.org/b",
        "ftp://example.com/x",
        "file:///etc/passwd",
        "https:///nohost",
        "example.com",
        "look at https://example.com",
        "",
        "https://example.com/\0x",
        "https://a.org:x/",
        "https://a.org/%zz",
        "https://[a.org]/",
    ] {
        assert_eq!(clip_url(bad.as_bytes()), None, "{bad:?}");
    }
    for (url, name) in [
        ("https://a.org/x/report%20one.pdf?v=2#p", "report one.pdf"),
        ("https://a.org/dir/", "dir"),
        ("https://a.org", "download"),
        ("https://a.org/..", "download"),
        ("https://a.org/a%2Fb", "download"),
        ("https://a.org/a%0Ab", "download"),
        ("https://a.org/%ff", "download"),
    ] {
        assert_eq!(name_for_url(url), name, "{url}");
    }
}

fn config(text: &str) -> Result<Config, String> {
    Config::parse(text.as_bytes(), Path::new("/home/me")).map_err(|errors| errors.join("\n"))
}

#[test]
fn a_whole_configuration_is_read() {
    let all = config(
        "[General]\nTerminal=st -d %d\nTerminalRun=st -d %d -e %c\nShowHidden=true\n\
         FullPathInTitle=false\nSortBy=modified\nIconSize=96\nIconFolders=~/Applications;/opt/apps/;~\n\
         [Interpreters]\npy=python3 -u\n[Types]\nfoo=application/x-foo\n\
         [Action view]\nName=View\nTypes=image/*\nCommand=viewer %f\nRemoteCommand=identify %f\n",
    ).expect("it is right");
    assert_eq!(all.terminal.template(), "st -d %d");
    assert!(all.shows_hidden && !all.has_full_path_in_title);
    assert_eq!((all.sort_by, all.icon_size), (SortBy::Modified, 96));
    let folders: Vec<_> = all.icon_folders.iter().map(ToString::to_string).collect();
    assert_eq!(folders, ["/home/me/Applications", "/opt/apps", "/home/me"]);
    assert_eq!(
        all.interpreter(OsStr::new("a.PY")),
        Some(&["python3".to_owned(), "-u".to_owned()][..])
    );
    // The section replaces the built-in list.
    assert_eq!(all.interpreter(OsStr::new("a.sh")), None);
    let mut builder = TypeTableBuilder::new();
    all.add_types(&mut builder);
    let table = builder.finish();
    let foo = table.of(OsStr::new("x.foo"), EntryKind::File, false);
    assert_eq!(table.name(foo), "application/x-foo");
    let [view] = all.actions.as_slice() else { return assert_eq!(all.actions.len(), 1) };
    assert!(view.is_for_type("image/png") && !view.is_for_type("imagex/png"));
    assert!(!view.is_for_folders());
    assert_eq!(view.remote_command.as_ref().map(Command::template), Some("identify %f"));
}

#[test]
fn the_example_is_right() {
    // Read by the tests, so that what is documented is what is taken.
    let example = config(include_str!("../../../docs/example.conf")).expect("it is right");
    assert_eq!(example.actions.len(), 3);
    assert_eq!(example.icon_folders.len(), 2);
    let built_in = Config::default();
    assert_eq!(example.terminal, built_in.terminal);
    assert_eq!(example.terminal_run, built_in.terminal_run);
    for name in ["a.sh", "a.bash", "a.py", "a.pl", "a.rb", ".sh", "sh", "a.txt"] {
        let name = OsStr::new(name);
        assert_eq!(example.interpreter(name), built_in.interpreter(name));
    }
}

#[test]
fn one_mistake_refuses_the_whole_configuration() {
    for (text, told) in [
        ("[Genral]\n", "unknown section [Genral]"),
        ("[General]\nTerminl=x\n", "unknown key \"Terminl\""),
        ("[General]\nShowHidden=yes\n", "expected true or false"),
        ("[General]\nSortBy=bigness\n", "expected name, modified or size"),
        ("[General]\nIconSize=8\n", "IconSize: expected a size in pixels from 16 to 256"),
        ("[General]\nIconFolders=Applications\n", "isn't an absolute path"),
        ("[General]\nTerminal=st %f\n", "not allowed here"),
        ("[General]\nTerminal=st \\q\n", "invalid escape"),
        ("[General]\nTerminalRun=st -d %d\n", "must contain %c"),
        ("[General]\nTerminal=st 'oops\n", "can't parse command"),
        ("[Interpreters]\n.py=python3\n", "not a valid extension"),
        ("[Interpreters]\npy=python3 %f\n", "no placeholders"),
        ("[Types]\nfoo=notamime\n", "not a valid extension and MIME type"),
        ("[Action ]\nName=x\nCommand=x\nTypes=*\n", "needs an id"),
        ("[Action a]\nName=x\nTypes=*\n", "Command"),
        ("[Action a]\nCommand=x\nTypes=*\n", "Name"),
        ("[Action a]\nName=x\nCommand=x\n", "matches nothing"),
        ("[Action a]\nName=x\nCommand=x\nTypes=image/png*\n", "type/* pattern"),
        ("[Action a]\nName=x\nCommand=x\nRemoteCommand=y %c\nTypes=*\n", "RemoteCommand"),
        ("[Action a]\nName=x\nCommand=x\nTypes=\\*\nDirectories=true\n", "Types: invalid escape"),
        ("not a key file", "not a [Group]"),
        ("a=b", "doesn't start with a [Group]"),
        ("[General]\nShowHidden=true\n[Bogus]\n", "unknown section"),
        ("[General]\n\0", "not UTF-8 text"),
    ] {
        assert!(config(text).is_err_and(|errors| errors.contains(told)), "{text:?}: {told}");
    }
    assert_eq!(config(""), Ok(Config::default()));
    let errors = config("[Bogus]\n[General]\nSortBy=x\nIconSize=x\n");
    assert_eq!(errors.map_err(|errors| errors.lines().count()), Err(3), "every one is told");
}

#[test]
fn a_view_that_was_chosen_is_found_again() {
    // As the C version writes it.
    let file = b"[Views]\n%2Fhome%2Fme%2FApps=icons\nws1%3A%2Fsrv=compact\n%2Fnew=spiral\n";
    let mut views = Views::parse(file).expect("it is right");
    let apps = here("/home/me/Apps").expect("a place");
    let odd = here("/a=b\n[c]").expect("a place");
    let srv = there("ws1", "/srv").expect("a place");
    assert_eq!(views.get(&apps), Some(ViewKind::Icons));
    assert_eq!(views.get(&srv), Some(ViewKind::Compact));
    assert_eq!(views.get(&here("/new").expect("a place")), None);
    assert_eq!(views.get(&odd), None);
    views.set(&odd, Some(ViewKind::Icons));
    views.set(&srv, Some(ViewKind::Icons));
    views.set(&apps, None);
    let again = Views::parse(views.to_text().as_bytes()).expect("it is right");
    assert_eq!(again.get(&odd), Some(ViewKind::Icons));
    assert_eq!(again.get(&srv), Some(ViewKind::Icons));
    assert_eq!(again.get(&apps), None);
}

#[test]
fn a_key_file_with_many_keys_is_read_at_once() {
    use std::fmt::Write as _;
    let mut text = "[Views]\n".to_owned();
    for n in 0..200_000 {
        writeln!(text, "k{n}=v").expect("it is right");
    }
    assert_eq!(KeyFile::parse(&text).map(|file| file.keys("Views").count()), Ok(200_000));
}

const ACTIONS: &str = "[Action extract]\nName=Extract\nTypes=application/zip;\nCommand=x %F\n\
    RemoteCommand=unzip %f\n[Action compress]\nName=Compress\nTypes=*\nDirectories=true\n\
    Command=c %F\n";

fn item(place: Option<Place>, type_name: &str, kind: ItemKind, is_script: bool) -> Vec<Item> {
    let shown = String::new();
    let item = |place| Item { place, shown, type_name: type_name.into(), kind, is_script };
    place.map(item).into_iter().collect()
}

/// A file that nobody may run.
const FILE: ItemKind = ItemKind::File { is_executable: false };

fn folder(place: Option<Place>) -> Vec<Item> {
    item(place, "inode/directory", ItemKind::Folder, false)
}

fn menu(on: MenuOn<'_>) -> String {
    menu_if(on, false)
}

fn menu_if(on: MenuOn<'_>, can_show: bool) -> String {
    let config = config(ACTIONS).expect("it is right");
    let word = |entry: &MenuEntry<'_>| {
        if let MenuEntry::Action(action) = entry {
            action.id.clone()
        } else {
            format!("{entry:?}").replace("Separator", "|")
        }
    };
    menu_entries(&config, on, can_show).iter().map(word).collect::<Vec<_>>().join(" ")
}

#[test]
fn a_menu_offers_what_can_be_done() {
    let zip = item(here("/d/a.zip"), "application/zip", FILE, false);
    assert_eq!(
        menu(MenuOn::Items(&zip)),
        "Open OpenWith | Cut Copy CopyPath | Trash Delete Rename | Executable | extract compress | \
         Properties"
    );
    assert!(menu_if(MenuOn::Items(&zip), true).starts_with("Open OpenInTab OpenWith | Cut"));
    let two = [zip.clone(), item(here("/d/t.txt"), "text/plain", FILE, false)].concat();
    assert_eq!(
        menu(MenuOn::Items(&two)),
        "Open OpenWith | Cut Copy CopyPath | Trash Delete | Executable | compress"
    );
    assert_eq!((common_type(&zip), common_type(&two)), (Some("application/zip"), None));
    let script = item(here("/d/go.sh"), "application/x-shellscript", FILE, true);
    assert_eq!(
        menu(MenuOn::Items(&script)),
        "Open OpenWith Run RunInTerminal | Cut Copy CopyPath | Trash Delete Rename | Executable | \
         compress | Properties"
    );
    let sub = folder(here("/d/sub"));
    assert_eq!(common_type(&sub), None);
    assert_eq!(
        menu(MenuOn::Items(&sub)),
        "Open OpenInTab OpenInWindow TerminalHere | Cut Copy PasteInto CopyPath | Trash Delete \
         Rename | compress | Properties"
    );
    let [sub] = sub.as_slice() else { return assert_eq!(sub.len(), 1) };
    assert_eq!(
        menu(MenuOn::PathBar(sub)),
        "Open OpenInTab OpenInWindow TerminalHere | Copy PasteInto CopyPath | compress | Properties"
    );
    assert_eq!(
        menu(MenuOn::Background(sub)),
        "CreateFolder CreateFile | Paste CopyPath | TerminalHere | compress | SortByName \
         SortByModified SortBySize | ShowHidden | Properties"
    );
}

#[test]
fn nothing_from_another_machine_is_run_here() {
    let program = ItemKind::File { is_executable: true };
    let zip = item(there("ws", "/d/a.zip"), "application/zip", program, true);
    assert_eq!(
        menu(MenuOn::Items(&zip)),
        "Open OpenWith | Cut Copy CopyPath | Trash Delete Rename | Executable | extract | Properties"
    );
    assert_eq!(zip.first().and_then(|item| item.run_words(&Config::default())), None);
    let sub = folder(there("ws", "/d"));
    let [sub] = sub.as_slice() else { return assert_eq!(sub.len(), 1) };
    assert_eq!(
        menu(MenuOn::PathBar(sub)),
        "Open OpenInTab OpenInWindow TerminalHere | Copy PasteInto CopyPath | Properties"
    );
}

#[test]
fn opening_runs_only_what_may_be_run() {
    let config = Config::default();
    let table = types("50:application/x-shellscript:*.sh\n", "");
    let folder = here("/d").expect("a place");
    let new = |name: &[u8], kind, is_executable| {
        let entry = Entry {
            name: OsStr::from_bytes(name).to_owned(),
            kind,
            is_link: false,
            is_unreadable: false,
            is_executable,
            size: 0,
            mtime_ns: 0,
        };
        Item::new(&config, &table, &folder, &entry).expect("a name")
    };
    let words = |item: &Item| item.run_words(&config).map(|words| words.join(OsStr::new(" ")));
    let program = new(b"prog", EntryKind::File, true);
    assert_eq!((program.opening(), program.can_run()), (Opening::Run, true));
    assert_eq!(program.type_name, "application/x-executable");
    assert_eq!(words(&program), Some("/d/prog".into()));
    let script = new(b"go.sh", EntryKind::File, true);
    assert_eq!((script.opening(), script.is_script), (Opening::RunInTerminal, true));
    assert_eq!(words(&script), Some("/d/go.sh".into()));
    let text = new(b"go.sh", EntryKind::File, false);
    assert_eq!((text.opening(), text.can_run()), (Opening::WithApplication, true));
    assert_eq!(words(&text), Some("sh /d/go.sh".into()));
    let plain = new(b"caf\xe9", EntryKind::File, false);
    assert_eq!((plain.opening(), plain.can_run()), (Opening::WithApplication, false));
    assert_eq!((words(&plain), plain.shown.as_str()), (None, "caf\u{fffd}"));
    let sub = new(b"sub.sh", EntryKind::Folder, false);
    assert_eq!((sub.opening(), sub.is_script, sub.can_run()), (Opening::Enter, false, false));
    assert_eq!(new(b"pipe", EntryKind::Pipe, false).opening(), Opening::WithApplication);
}

#[test]
fn the_ssh_configuration_names_machines() {
    let text = "# my machines\nHost ws1 ws2\n  HostName 10.0.0.2\nhost=laptop\n  \
                Host *.lan !bad ws1 gw # a comment\nMatch host x\nHost -oProxyCommand=evil\n\
                HostName notahostline\nHost\n";
    let hosts = ssh_hosts(text);
    let names: Vec<_> = hosts.iter().map(Host::as_str).collect();
    assert_eq!(names, ["ws1", "ws2", "laptop", "gw"]);
}
