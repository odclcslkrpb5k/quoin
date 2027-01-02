//! What `logic` decides, from the outside, for `tests/programs/logic.py`. Never installed.
//!
//! ```text
//! WHAT HEX HEX...  ->  "none", or "[word] [word]...", as `escape_ascii` writes bytes
//! ```
//!
//! Places are typed as addresses: `/path` or `host:/path`.

use std::cmp::Ordering;
use std::ffi::{OsStr, OsString};
use std::io::{BufRead as _, BufReader, Write as _, stdin, stdout};
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use base::EntryKind;
use logic::{
    Address, Clip, Command, Config, Host, Item, ItemKind, MenuEntry, MenuOn, Pick, Place,
    Placeholder, SortBy, Start, TypeTableBuilder, clip_url, extension_for, format_gnome,
    format_places, format_text, format_uri_list, menu_entries, name_for_url, natural_compare,
    parse_gnome, parse_places, parse_selects, parse_uri_list, pick_target, sort_key,
};

/// What an input gives: words, each written as hex, or a plain one.
type Said = Option<Vec<Vec<u8>>>;

fn from_hex(hex: &str) -> Option<Vec<u8>> {
    let digits: Option<Vec<u8>> =
        hex.chars().map(|c| c.to_digit(16).and_then(|d| u8::try_from(d).ok())).collect();
    digits?
        .chunks(2)
        .map(|pair| {
            pair.iter().try_fold(0_u8, |byte, digit| byte.checked_mul(16)?.checked_add(*digit))
        })
        .collect()
}

fn path(bytes: &[u8]) -> PathBuf {
    OsString::from_vec(bytes.to_vec()).into()
}

fn paths(all: &[Vec<u8>]) -> Vec<PathBuf> {
    all.iter().map(|bytes| path(bytes)).collect()
}

fn bytes(path: impl AsRef<OsStr>) -> Vec<u8> {
    path.as_ref().as_bytes().to_vec()
}

fn yes(is: bool) -> Vec<u8> {
    if is { b"yes".to_vec() } else { b"no".to_vec() }
}

fn place(text: &[u8]) -> Option<Place> {
    match Address::parse(OsStr::from_bytes(text))? {
        Address { host: Some(host), start: Start::Root, path } => Place::there(&host, &path),
        Address { host: None, start: Start::Root, path } => Place::here(&path),
        Address { .. } => None,
    }
}

fn shown(places: &[Place]) -> impl Iterator<Item = Vec<u8>> {
    places.iter().flat_map(|place| {
        let host = place.host().map_or("", Host::as_str);
        [host.as_bytes().to_vec(), place.path_there().to_vec()]
    })
}

fn command(args: &[Vec<u8>]) -> Said {
    let [allowed, template, folder, files @ ..] = args else { return None };
    let allowed: Vec<_> = allowed
        .iter()
        .filter_map(|letter| match letter {
            b'd' => Some(Placeholder::Folder),
            b'f' => Some(Placeholder::File),
            b'F' => Some(Placeholder::Files),
            b'c' => Some(Placeholder::Run),
            _ => None,
        })
        .collect();
    let command = Command::parse(str::from_utf8(template).ok()?, &allowed).ok()?;
    let folder = path(folder);
    let runs = if command.uses(Placeholder::Run) {
        vec![command.around(&folder, &files.iter().map(|f| path(f).into()).collect::<Vec<_>>())]
    } else {
        command.for_files(&folder, &paths(files))
    };
    let mut out = Vec::new();
    for run in runs {
        out.extend(run.into_iter().map(OsString::into_vec));
        out.push(b"|".to_vec());
    }
    Some(out)
}

fn type_of(args: &[Vec<u8>]) -> Said {
    let [globs, icons, name] = args else { return None };
    let mut builder = TypeTableBuilder::new();
    let count = builder.add_globs(globs);
    builder.add_generic_icons(icons);
    let table = builder.finish();
    let id = table.of(OsStr::from_bytes(name), EntryKind::File, false);
    let words = [table.name(id), table.icon(id), table.generic_icon(id), &count.to_string()];
    Some(words.map(|word| word.as_bytes().to_vec()).to_vec())
}

/// Everything that a configuration says, or none if it is refused.
fn config(data: &[u8]) -> Said {
    let config = Config::parse(data, Path::new("/home/me")).ok()?;
    let sort_by = match config.sort_by {
        SortBy::Name => "name",
        SortBy::Modified => "modified",
        SortBy::Size => "size",
    };
    let mut out = vec![
        config.terminal.template().as_bytes().to_vec(),
        config.terminal_run.template().as_bytes().to_vec(),
        yes(config.shows_hidden),
        yes(config.has_full_path_in_title),
        sort_by.into(),
        config.icon_size.to_string().into(),
    ];
    out.extend(config.icon_folders.iter().map(|place| place.path_there().to_vec()));
    for name in ["a.sh", "a.PY", "a.b.c", "a.c", ".sh", "sh"] {
        out.push(b"|".to_vec());
        let words = config.interpreter(OsStr::new(name)).unwrap_or_default();
        out.extend(words.iter().map(|word| word.as_bytes().to_vec()));
    }
    let mut builder = TypeTableBuilder::new();
    config.add_types(&mut builder);
    let table = builder.finish();
    for name in ["a.sh", "a.b.c", "a.C"] {
        out.push(table.name(table.of(OsStr::new(name), EntryKind::File, false)).into());
    }
    for action in &config.actions {
        let remote = action.remote_command.as_ref().map_or("-", Command::template);
        let texts = ["|", &action.id, &action.name, action.command.template(), remote];
        out.extend(texts.map(|text| text.as_bytes().to_vec()));
        out.push(yes(action.is_for_folders()));
        out.extend(["image/png", "text/plain"].map(|name| yes(action.is_for_type(name))));
    }
    Some(out)
}

/// `CONFIG ON`, then for each item `KIND PLACE TYPE`.
fn menu(args: &[Vec<u8>]) -> Said {
    let [data, on, rest @ ..] = args else { return None };
    let config = Config::parse(data, Path::new("/home/me")).ok()?;
    let mut items = Vec::new();
    for item in rest.chunks(3) {
        let [kind, at, type_name] = item else { return None };
        items.push(Item {
            place: place(at)?,
            shown: String::new(),
            type_name: str::from_utf8(type_name).ok()?.to_owned(),
            kind: match kind.first()? {
                b'd' => ItemKind::Folder,
                b'o' => ItemKind::Other,
                _ => ItemKind::File { is_executable: kind.contains(&b'x') },
            },
            is_script: kind.contains(&b's'),
        });
    }
    let on = match (on.as_slice(), items.as_slice()) {
        (b"items", items) => MenuOn::Items(items),
        (b"background", [item]) => MenuOn::Background(item),
        (b"path-bar", [item]) => MenuOn::PathBar(item),
        _ => return None,
    };
    let name = |entry: &MenuEntry<'_>| {
        match entry {
            MenuEntry::Separator => "|",
            MenuEntry::Open => "open",
            MenuEntry::OpenInTab => "open-tab",
            MenuEntry::OpenInWindow => "open-window",
            MenuEntry::OpenWith => "with",
            MenuEntry::Run => "exec",
            MenuEntry::RunInTerminal => "exec-term",
            MenuEntry::TerminalHere => "term-here",
            MenuEntry::Action(action) => &action.id,
            MenuEntry::Cut => "cut",
            MenuEntry::Copy => "copy",
            MenuEntry::CopyPath => "copy-path",
            MenuEntry::Paste => "paste",
            MenuEntry::PasteInto => "paste-into",
            MenuEntry::Trash => "trash",
            MenuEntry::Delete => "delete",
            MenuEntry::Rename => "rename",
            MenuEntry::Executable => "executable",
            MenuEntry::Properties => "properties",
            MenuEntry::CreateFolder => "create-folder",
            MenuEntry::CreateFile => "create-file",
            MenuEntry::SortByName => "sort-name",
            MenuEntry::SortByModified => "sort-mtime",
            MenuEntry::SortBySize => "sort-size",
            MenuEntry::ShowHidden => "hidden",
        }
        .into()
    };
    Some(menu_entries(&config, on, false).iter().map(name).collect())
}

fn clip(clip: &Clip<PathBuf>) -> Vec<Vec<u8>> {
    [yes(clip.is_cut)].into_iter().chain(clip.items.iter().map(bytes)).collect()
}

fn answer(what: &str, args: &[Vec<u8>]) -> Said {
    let first = args.first()?;
    let text = || str::from_utf8(first).ok();
    Some(match (what, args) {
        ("key", _) => vec![sort_key(text()?).into_bytes()],
        ("compare", [a, b]) => {
            let key = |name| Some(sort_key(str::from_utf8(name).ok()?));
            let order = natural_compare(key(a)?.as_bytes(), key(b)?.as_bytes());
            vec![match order {
                Ordering::Less => b"<".to_vec(),
                Ordering::Equal => b"=".to_vec(),
                Ordering::Greater => b">".to_vec(),
            }]
        }
        ("place", _) => {
            let place = place(first)?;
            let shown = [place.shown_name(), place.to_string(), place.parent().to_string()];
            let name = place.name().as_bytes().to_vec();
            [place.path_there().to_vec(), name]
                .into_iter()
                .chain(shown.map(String::into_bytes))
                .collect()
        }
        ("join", [start, rest]) => {
            vec![place(start)?.join(Path::new(OsStr::from_bytes(rest)))?.path_there().to_vec()]
        }
        ("related", [a, b]) => {
            let (a, b) = (place(a)?, place(b)?);
            vec![yes(a == b), yes(a.is_under(&b)), yes(a.is_child_of(&b))]
        }
        ("address", _) => {
            let address = Address::parse(OsStr::from_bytes(first))?;
            let start = match address.start {
                Start::Root => "root",
                Start::Home => "home",
                Start::Current => "current",
            };
            let host = address.host.as_ref().map_or("", Host::as_str);
            vec![host.as_bytes().to_vec(), start.as_bytes().to_vec(), bytes(address.path)]
        }
        ("select", [current, args @ ..]) => {
            let args: Vec<_> = paths(args).into_iter().map(OsString::from).collect();
            let mut out = Vec::new();
            for select in parse_selects(&args, &place(current)?, "some-machine").ok()? {
                out.push(b"|".to_vec());
                out.push(select.folder.path_there().to_vec());
                out.extend(select.names.into_iter().map(OsString::into_vec));
            }
            out
        }
        ("command", _) => command(args)?,
        ("type", _) => type_of(args)?,
        ("config", _) => config(first)?,
        ("menu", _) => menu(args)?,
        ("gnome", _) => clip(&parse_gnome(first)),
        ("uris", _) => clip(&Clip { is_cut: false, items: parse_uri_list(first) }),
        ("places", _) => {
            let clip = parse_places(first);
            [yes(clip.is_cut)].into_iter().chain(shown(&clip.items)).collect()
        }
        ("say", _) => {
            let items = paths(args);
            let places = args.iter().map(|arg| place(arg)).collect::<Option<_>>()?;
            let (uris, plain) = (format_uri_list(&items), format_text(&items));
            let gnome = format_gnome(&Clip { is_cut: true, items });
            let places = format_places(&Clip { is_cut: false, items: places });
            [gnome, uris, plain, places].map(String::into_bytes).to_vec()
        }
        ("pick", _) => {
            let targets: Option<Vec<_>> = args.iter().map(|a| str::from_utf8(a).ok()).collect();
            match pick_target(&targets?)? {
                Pick::Media(target) => vec![b"media".to_vec(), target.to_ascii_lowercase().into()],
                Pick::Text(target) => vec![b"text".to_vec(), target.to_ascii_lowercase().into()],
            }
        }
        ("url", _) => vec![clip_url(first)?.as_bytes().to_vec()],
        ("url-name", _) => vec![name_for_url(clip_url(first)?).into_bytes()],
        ("extension", _) => vec![extension_for(text()?).as_bytes().to_vec()],
        _ => return None,
    })
}

fn main() -> ExitCode {
    for line in BufReader::new(stdin()).lines() {
        let Ok(line) = line else { return ExitCode::FAILURE };
        let mut words = line.split(' ');
        let what = words.next().unwrap_or_default();
        let Some(args) = words.map(from_hex).collect::<Option<Vec<_>>>() else {
            return ExitCode::from(2);
        };
        let said = match answer(what, &args) {
            Some(words) => {
                let words = words.iter().map(|word| format!(" [{}]", word.escape_ascii()));
                words.collect::<Vec<_>>().concat()
            }
            None => " none".to_owned(),
        };
        if writeln!(stdout(), "{said}").is_err() {
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}
