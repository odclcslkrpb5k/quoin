#![no_main]
//! What other programs and people write for Quoin to read: the first byte says as what.
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::Path;

use libfuzzer_sys::fuzz_target;
use logic::{
    Address, AppAbout, Command, Config, KeyFile, Place, Placeholder, TypeTableBuilder, Views,
    clip_url, format_gnome, format_moved_tab, format_places, name_for_url, natural_compare,
    natural_start, parse_gnome, parse_moved_tab, parse_places, parse_selects, sort_key,
};

const ALL: [Placeholder; 4] =
    [Placeholder::Folder, Placeholder::File, Placeholder::Files, Placeholder::Run];

fuzz_target!(|data: &[u8]| {
    let Some((what, data)) = data.split_first() else { return };
    let text = str::from_utf8(data);
    match what % 9 {
        0 => {
            if let Ok(config) = Config::parse(data, Path::new("/home/me")) {
                let _words = config.interpreter(OsStr::from_bytes(data));
                config.add_types(&mut TypeTableBuilder::new());
            }
        }
        1 => {
            let clip = parse_places(data);
            assert_eq!(parse_places(format_places(&clip).as_bytes()), clip);
            if let Some(tab) = parse_moved_tab(data) {
                assert_eq!(parse_moved_tab(format_moved_tab(&tab).as_bytes()), Some(tab));
            }
        }
        2 => {
            let clip = parse_gnome(data);
            assert_eq!(parse_gnome(format_gnome(&clip).as_bytes()), clip);
        }
        3 => {
            if let Some(address) = Address::parse(OsStr::from_bytes(data)) {
                // Never what ssh would read as an option.
                assert!(address.host.is_none_or(|host| !host.as_str().starts_with('-')));
            }
            let args = [OsString::from_vec(data.to_vec())];
            if let Some(home) = Place::here(Path::new("/home/me")) {
                let _folders = parse_selects(&args, &home, "here");
            }
        }
        4 => {
            let mut builder = TypeTableBuilder::new();
            builder.add_globs(data);
            builder.add_generic_icons(data);
            let _table = builder.finish();
        }
        5 => {
            if let Some(url) = clip_url(data) {
                let name = name_for_url(url);
                assert!(!name.is_empty() && !name.contains(['/', '\0']) && name != "..");
            }
        }
        6 => {
            let Ok(command) = text.map(|text| Command::parse(text, &ALL)) else { return };
            if let Ok(command) = command {
                let runs = command.for_files(Path::new("/"), &["/a b".into(), "/-c".into()]);
                assert!(
                    runs.iter().all(|run| run.first().is_some_and(|program| !program.is_empty()))
                );
            }
        }
        8 => {
            if let Some(icon) = AppAbout::parse(data).and_then(|about| about.icon) {
                assert_eq!(icon.in_square(48).pixels.len(), 48 * 48);
            }
            let label = AppAbout { name: Some(String::new()), ..AppAbout::default() };
            let _label = text.map(|text| label.label(text));
        }
        _ => {
            let Ok(text) = text else { return };
            if let Ok(file) = KeyFile::parse(text) {
                let again = KeyFile::parse(&file.to_string()).expect("what was written is read");
                assert!(again.groups().eq(file.groups()));
            }
            let _views = Views::parse(data);
            if let Some((a, b)) = text.split_once('\n') {
                let (a, b) = (sort_key(a), sort_key(b));
                let order = natural_compare(a.as_bytes(), b.as_bytes());
                assert_eq!(natural_compare(b.as_bytes(), a.as_bytes()), order.reverse());
                let start = natural_start(a.as_bytes()).cmp(&natural_start(b.as_bytes()));
                assert!(start.is_eq() || start == order);
            }
        }
    }
});
