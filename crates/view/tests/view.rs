//! Selecting, moving, scrolling and searching. The scenarios are those of the C version's
//! tests/test-view.c, with places measured by a font whose letters are all 7 pixels wide.

#![expect(clippy::expect_used, reason = "a test's own helpers may fail the test")]

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::time::Duration;

use base::{Entry, EntryKind, GitFolder, GitState};
use logic::{SortBy, TypeTable, TypeTableBuilder};
use proptest::prelude::*;
use view::{
    Did, DropOn, FileView, Folder, Handle, Held, Item, Key, Mode, Place, Row, Scroll, Sizes, Style,
    Update,
};

/// A moment.
const NOW: Duration = Duration::from_secs(100);
/// No other key held.
const NONE: Held = Held { ctrl: false, shift: false };
/// Ctrl held.
const CTRL: Held = Held { ctrl: true, shift: false };
/// Shift held.
const SHIFT: Held = Held { ctrl: false, shift: true };

fn types() -> TypeTable {
    TypeTableBuilder::new().finish()
}

/// "name" is a file, "name/" a folder.
fn row(name: &str) -> Row {
    let (name, kind) =
        name.strip_suffix('/').map_or((name, EntryKind::File), |name| (name, EntryKind::Folder));
    let entry = Entry {
        name: name.into(),
        kind,
        is_link: false,
        is_unreadable: false,
        is_executable: false,
        size: 0,
        mtime_ns: 0,
    };
    Row::new(entry, &types())
}

/// How much there is after what is in sight.
fn rest(scroll: Scroll) -> i64 {
    scroll.length.saturating_sub(scroll.position).saturating_sub(scroll.page)
}

/// Whatever came of it.
fn drop_did(_: Did) {}

fn listing(names: impl IntoIterator<Item = String>) -> Update {
    let rows = names.into_iter().map(|name| row(&name)).collect();
    Update::Chunk { is_first: true, is_last: true, is_live: true, free: None, rows }
}

fn change(removed: &[&OsStr], names: &[&str]) -> Update {
    let removed = removed.iter().map(|&name| name.to_owned()).collect();
    Update::Change { free: None, removed, rows: names.iter().map(|name| row(name)).collect() }
}

fn measure(style: Style, name: &str) -> i32 {
    let letter = if style == Style::Plain { 7 } else { 8 };
    i32::try_from(name.chars().count()).unwrap_or(i32::MAX).saturating_mul(letter)
}

fn lay_out(view: &mut FileView, width: i32, height: i32) {
    view.layout(Sizes { width, height, text_height: 16 }, 1, measure);
    assert!(!view.is_stale());
}

/// Three folders, files with numbers, an archive, a long name and one that isn't ASCII, in a view
/// of 500 by 160 pixels: 8 rows of 18.
fn view_of(files: u32) -> FileView {
    let mut view = FileView::new(Folder::new(SortBy::Name, false), Mode::Compact);
    let mut names: Vec<String> = ["Dir A/", "Dir B/", "Dir C/"].map(str::to_owned).into();
    names.extend((0..files).map(|n| format!("file{n:02}.txt")));
    let long = "zz a very long file name that should be shortened in the middle because it is far \
                too wide for any sensible column.txt";
    names.extend(["archive.zip", long, "ünïcödé näme.txt"].map(str::to_owned));
    view.update([listing(names)], NOW);
    lay_out(&mut view, 500, 160);
    view
}

fn at(view: &FileView, place: usize) -> Handle {
    view.folder().at(place).expect("there are that many").0
}

fn name_of(view: &FileView, handle: Option<Handle>) -> String {
    let row = handle.and_then(|handle| view.folder().get(handle));
    row.map_or_else(|| "(none)".to_owned(), |row| row.shown().into_owned())
}

fn cursor(view: &FileView) -> String {
    name_of(view, view.cursor())
}

fn cursor_place(view: &FileView) -> Option<usize> {
    view.cursor().and_then(|cursor| view.folder().place(cursor))
}

fn everything(view: &FileView) -> Vec<Item<'_>> {
    view.items(Place { x: 0, y: 0, width: 500, height: 500 }).collect()
}

/// A point on an item that is in sight.
fn point(view: &FileView, place: usize) -> (i32, i32) {
    let handle = at(view, place);
    let items = everything(view);
    let item = items.iter().find(|item| item.handle == handle).expect("it is in sight");
    (item.place.x.saturating_add(2), item.place.y.saturating_add(2))
}

fn press(view: &mut FileView, place: usize, held: Held, count: u8) -> Did {
    let (x, y) = point(view, place);
    view.press(x, y, held, count)
}

fn click(view: &mut FileView, place: usize, held: Held) {
    assert_eq!(press(view, place, held, 1), Did::Done);
    view.release();
}

fn keys(view: &mut FileView, held: Held, keys: &[Key]) {
    for &key in keys {
        assert_eq!(view.key(key, held, NOW), Did::Done, "{key:?}");
    }
}

fn typed(view: &mut FileView, text: &str) -> Vec<Did> {
    text.chars().map(|letter| view.key(Key::Letter(letter), NONE, NOW)).collect()
}

#[test]
fn items_stand_in_columns() {
    let view = view_of(30);
    let names: Vec<String> = (0..5).map(|n| name_of(&view, Some(at(&view, n)))).collect();
    assert_eq!(names, ["Dir A", "Dir B", "Dir C", "archive.zip", "file00.txt"]);
    assert_eq!(view.item_at(5, 2), Some(at(&view, 0)));
    assert_eq!(view.item_at(5, 7 * 18 + 2), Some(at(&view, 7)));
    assert_eq!([view.item_at(5, 8 * 18 + 2), view.item_at(-1, 2), view.item_at(5, -1)], [None; 3]);
    // The first column is as wide as "archive.zip": 11 letters, the icon and what is around them.
    assert_eq!(view.item_at(11 * 7 + 27, 2), Some(at(&view, 0)));
    assert_eq!(view.item_at(11 * 7 + 28, 2), Some(at(&view, 8)));
}

/// Handles begin anew in every folder: a width must not be taken for another folder's name.
#[test]
fn another_folder_has_widths_of_its_own() {
    let mut view = view_of(30);
    let mut folder = Folder::new(SortBy::Name, false);
    folder.update([listing(["movies-and-other-long-named-things".to_owned()])], NOW);
    view.open(folder);
    lay_out(&mut view, 500, 160);
    assert_eq!(view.scroll().length, 34 * 7 + 28);
}

#[test]
fn a_name_is_measured_once() {
    let mut view = view_of(30);
    let mut count = 0_u32;
    let mut lay_out = |view: &mut FileView, fonts| {
        count = 0;
        let sizes = Sizes { width: 400, height: 100, text_height: 16 };
        view.layout(sizes, fonts, |style, name| {
            count = count.saturating_add(1);
            measure(style, name)
        });
        count
    };
    assert_eq!(lay_out(&mut view, 1), 0);
    view.update([change(&[], &["new"])], NOW);
    assert_eq!(lay_out(&mut view, 1), 1);
    // Bold now, so wider.
    view.set_edited(HashSet::from(["new".into()]));
    assert_eq!(lay_out(&mut view, 1), 1);
    // Other fonts.
    assert_eq!(lay_out(&mut view, 2), 37);
}

#[test]
fn the_keyboard_moves_and_selects() {
    let mut view = view_of(30);
    let len = view.folder().len();
    keys(&mut view, NONE, &[Key::Down]);
    assert_eq!(cursor(&view), "Dir A", "there was no cursor");
    keys(&mut view, NONE, &[Key::Down]);
    assert_eq!((cursor(&view).as_str(), view.selected_len()), ("Dir B", 1));
    for (key, place) in [
        (Key::Right, 9),
        (Key::Left, 1),
        (Key::End, len - 1),
        (Key::Right, len - 1),
        (Key::Home, 0),
        (Key::Up, 0),
    ] {
        keys(&mut view, NONE, &[key]);
        assert_eq!(cursor_place(&view), Some(place), "{key:?}");
    }
    keys(&mut view, SHIFT, &[Key::Down, Key::Down]);
    assert_eq!(view.selected_len(), 3);
    // Ctrl moves the cursor alone, and Space selects or not.
    keys(&mut view, CTRL, &[Key::Down, Key::Down]);
    assert_eq!(view.selected_len(), 3);
    assert!(view.cursor().is_some_and(|cursor| !view.is_selected(cursor)));
    keys(&mut view, NONE, &[Key::Letter(' ')]);
    assert_eq!(view.selected_len(), 4);
    keys(&mut view, NONE, &[Key::Letter(' ')]);
    assert_eq!(view.selected_len(), 3);
    keys(&mut view, CTRL, &[Key::Letter('a')]);
    assert_eq!(view.selected_len(), len);
    assert_eq!(view.key(Key::Letter('c'), CTRL, NOW), Did::Unused, "a shortcut of the window's");
    keys(&mut view, NONE, &[Key::Home]);
    assert_eq!(view.key(Key::Enter, NONE, NOW), Did::Open);
    assert_eq!(view.key(Key::Menu, NONE, NOW), Did::Menu);
}

#[test]
fn enter_opens_what_the_cursor_is_on() {
    let mut view = view_of(3);
    assert_eq!(view.key(Key::Enter, NONE, NOW), Did::Done, "nothing to open");
    keys(&mut view, CTRL, &[Key::Down]);
    assert_eq!(view.selected_len(), 0);
    assert_eq!(view.key(Key::Enter, NONE, NOW), Did::Open);
    assert_eq!(view.selected(), [at(&view, 0)]);
}

#[test]
fn the_mouse_selects() {
    let mut view = view_of(30);
    click(&mut view, 4, NONE);
    assert_eq!((cursor(&view).as_str(), view.selected_len()), ("file00.txt", 1));
    click(&mut view, 6, CTRL);
    assert_eq!(view.selected_len(), 2);
    click(&mut view, 6, CTRL);
    assert_eq!(view.selected_len(), 1);
    // A range begins where the last click was.
    click(&mut view, 8, SHIFT);
    assert_eq!(view.selected_len(), 3);
    click(&mut view, 4, NONE);
    click(&mut view, 8, SHIFT);
    assert_eq!(view.selected(), [4, 5, 6, 7, 8].map(|place| at(&view, place)));
    // The menu is for what is under the pointer.
    let (x, y) = point(&view, 1);
    assert_eq!(view.press_menu(x, y), Did::Menu);
    assert_eq!((cursor(&view).as_str(), view.selected_len()), ("Dir B", 1));
    click(&mut view, 2, NONE);
    assert_eq!(press(&mut view, 2, NONE, 2), Did::Open);
    assert_eq!(press(&mut view, 2, NONE, 3), Did::Done);
    // On nothing.
    assert_eq!(view.press(5, 159, NONE, 1), Did::Done);
    assert_eq!(view.selected_len(), 0);
}

/// The second click is on what the first one was, or opens nothing.
#[test]
fn a_double_click_opens_only_what_it_began_on() {
    let mut view = view_of(30);
    let (x, y) = point(&view, 4);
    assert_eq!(view.press(x, y, NONE, 1), Did::Done);
    view.release();
    view.update([change(&[], &["aa"])], NOW);
    assert_eq!(view.item_at(x, y), None, "nobody has seen the new order yet");
    lay_out(&mut view, 500, 160);
    assert_ne!(view.item_at(x, y), view.cursor());
    assert_eq!(view.press(x, y, NONE, 2), Did::Done);
}

#[test]
fn a_press_on_the_selection_may_become_a_drag_of_it() {
    let mut view = view_of(30);
    view.select_all();
    let all = view.selected_len();
    assert_eq!(press(&mut view, 4, NONE, 1), Did::Done);
    assert_eq!((view.selected_len(), cursor(&view).as_str()), (all, "file00.txt"));
    view.release();
    assert_eq!(view.selected(), [at(&view, 4)]);

    view.select_all();
    assert_eq!(press(&mut view, 4, NONE, 1), Did::Done);
    assert_eq!(view.drag(), Some(at(&view, 4)));
    view.release();
    assert_eq!(view.selected_len(), all, "a drag leaves it as it is");

    assert_eq!(press(&mut view, 5, NONE, 1), Did::Done);
    view.release();
    // What was taken out of the selection isn't dragged, nor what is gone.
    click(&mut view, 5, NONE);
    assert_eq!(press(&mut view, 5, CTRL, 1), Did::Done);
    assert_eq!(view.drag(), None);
    assert_eq!(press(&mut view, 5, NONE, 1), Did::Done);
    view.update([change(&[OsStr::new("file01.txt")], &[])], NOW);
    assert_eq!(view.drag(), None);
}

#[test]
fn drops_go_into_a_folder_or_here() {
    let mut view = view_of(30);
    let [a, b, file] = [0, 1, 4].map(|place| point(&view, place));
    let folder = |view: &FileView, place| Some(DropOn::Folder(at(view, place)));
    assert_eq!(view.drop_on(a.0, a.1, false), folder(&view, 0));
    assert_eq!(view.drop_on(file.0, file.1, false), Some(DropOn::Here));
    view.select_only(at(&view, 0));
    assert_eq!(view.drop_on(a.0, a.1, true), None, "into itself");
    assert_eq!(view.drop_on(file.0, file.1, true), None, "where it is");
    assert_eq!(view.drop_on(b.0, b.1, true), folder(&view, 1));
    view.update([Update::Failed(13)], NOW);
    assert_eq!(view.drop_on(a.0, a.1, false), None, "there is no folder");
}

#[test]
fn a_drag_near_an_edge_scrolls() {
    let mut view = view_of(200);
    assert!(!view.scroll_for_drag(10, 10), "it is at the start");
    assert!(!view.scroll_for_drag(250, 10));
    assert!(view.scroll_for_drag(490, 10) && view.scroll_for_drag(490, 10));
    assert_eq!(view.scroll().position, 48);
    assert!(view.scroll_for_drag(10, 10));
    assert_eq!(view.scroll().position, 24);
}

#[test]
fn typing_finds_a_name() {
    let mut view = view_of(30);
    assert_eq!(typed(&mut view, "f"), [Did::Done]);
    assert_eq!(cursor(&view), "file00.txt");
    typed(&mut view, "ile1");
    assert_eq!((cursor(&view).as_str(), view.search()), ("file10.txt", "file1"));
    keys(&mut view, NONE, &[Key::Backspace]);
    assert_eq!((cursor(&view).as_str(), view.search()), ("file00.txt", "file"));
    keys(&mut view, NONE, &[Key::Escape]);
    assert_eq!(view.search(), "");
    let unused = [Key::Escape, Key::Backspace].map(|key| view.key(key, NONE, NOW));
    assert_eq!(unused, [Did::Unused; 2], "they are the window's now");
    typed(&mut view, "ÜN");
    assert_eq!(cursor(&view), "ünïcödé näme.txt");
    keys(&mut view, NONE, &[Key::Escape]);
    typed(&mut view, "DIR B");
    assert_eq!((cursor(&view).as_str(), view.selected_len()), ("Dir B", 1));
    keys(&mut view, NONE, &[Key::Escape]);
    assert_eq!(typed(&mut view, "fx"), [Did::Done, Did::Missed]);
    assert_eq!(cursor(&view), "file00.txt", "it stays");

    // It is forgotten after a second, and then begins anew.
    let later = NOW.saturating_add(Duration::from_secs(1));
    assert_eq!(view.search_until(), Some(later));
    assert_eq!(view.key(Key::Letter('d'), NONE, later), Did::Done);
    assert_eq!((view.search(), cursor(&view).as_str()), ("d", "Dir A"));
}

#[test]
fn what_is_gone_is_not_selected() {
    let mut view = view_of(30);
    let [fifth, ninth] = [5, 9].map(|place| at(&view, place));
    view.select_only(fifth);
    let name: OsString = name_of(&view, Some(fifth)).into();
    view.update([change(&[&name], &["aaa-new.txt"])], NOW);
    assert_eq!((view.selected_len(), cursor_place(&view)), (0, Some(5)));
    view.select_only(ninth);
    view.update([change(&[], &[".now-hidden"])], NOW);
    assert_eq!(view.selected(), [ninth]);
    // Hidden is as good as gone.
    view.set_shows_hidden(true);
    let hidden = view.folder().find(OsStr::new(".now-hidden")).expect("it is there");
    view.select([ninth, hidden]);
    assert_eq!(view.selected_len(), 2);
    view.set_shows_hidden(false);
    assert_eq!(view.selected(), [ninth]);
}

#[test]
fn the_cursor_stays_in_sight() {
    let mut view = view_of(200);
    keys(&mut view, NONE, &[Key::End]);
    let scroll = view.scroll();
    assert!(scroll.position > 0 && scroll.is_sideways);
    assert_eq!(view.cursor(), Some(at(&view, view.folder().len() - 1)));
    keys(&mut view, NONE, &[Key::Home]);
    assert_eq!(view.scroll().position, 0);
    keys(&mut view, NONE, &[Key::PageDown]);
    assert!(everything(&view).iter().any(|item| item.is_cursor));
}

/// It may be asked for before the item has a place, and layouts come in twos.
#[test]
fn an_item_is_shown_once_there_is_a_layout() {
    let mut view = FileView::new(Folder::new(SortBy::Name, false), Mode::Compact);
    view.update([listing((0..500).map(|n| format!("file{n:03}")))], NOW);
    let last = view.folder().find(OsStr::new("file400")).expect("it is there");
    view.select_only(last);
    let is_shown = |view: &FileView| everything(view).iter().any(|item| item.handle == last);
    lay_out(&mut view, 500, 160);
    assert!(is_shown(&view));
    // Less room, beside the scrollbar.
    lay_out(&mut view, 500, 140);
    assert!(is_shown(&view));
    // Then it is the user's to scroll.
    view.scroll_to(0);
    lay_out(&mut view, 500, 140);
    assert_eq!(view.scroll().position, 0);
}

#[test]
fn icons_stand_in_rows() {
    let mut view = view_of(30);
    view.set_mode(Mode::Icons(48));
    lay_out(&mut view, 500, 300);
    // Cells of 48 + 56 pixels, 4 to a row.
    let name_at = |view: &FileView, x, y| name_of(view, view.item_at(x, y));
    assert_eq!([50, 150, 450].map(|x| name_at(&view, x, 10)), ["Dir A", "Dir B", "(none)"]);
    for (key, place) in [(Key::Home, 0), (Key::Right, 1), (Key::Down, 5), (Key::Up, 1)] {
        keys(&mut view, NONE, &[key]);
        assert_eq!(cursor_place(&view), Some(place), "{key:?}");
    }
    keys(&mut view, NONE, &[Key::End]);
    let scroll = view.scroll();
    assert!(scroll.position > 0 && !scroll.is_sideways);
    keys(&mut view, NONE, &[Key::Home]);
    assert_eq!(view.scroll().position, 0);
    keys(&mut view, NONE, &[Key::Right]);
    view.set_mode(Mode::Compact);
    lay_out(&mut view, 500, 160);
    assert_eq!((cursor(&view).as_str(), view.scroll().position), ("Dir B", 0));
}

#[test]
fn names_look_like_their_state() {
    let mut view = view_of(3);
    let names = vec![("Dir A".into(), GitState::Modified), ("Dir B".into(), GitState::Ignored)];
    view.set_git(GitFolder { names, others: GitState::None, ..GitFolder::default() });
    view.set_edited(HashSet::from(["Dir B".into(), "Dir C".into()]));
    assert!(view.is_stale(), "bold names are wider");
    lay_out(&mut view, 500, 160);
    let looks: Vec<_> =
        everything(&view).iter().take(4).map(|i| (i.style, i.git, i.is_edited)).collect();
    let expected = [
        (Style::Bold, GitState::Modified, false),
        (Style::BoldItalic, GitState::Ignored, true),
        (Style::Bold, GitState::None, true),
        (Style::Plain, GitState::None, false),
    ];
    assert_eq!(looks, expected);
    // The same again, with another summary: nothing to lay out.
    let same = GitFolder { summary: Some("main".to_owned()), ..view.git().clone() };
    view.set_git(same);
    assert!(!view.is_stale());
}

#[test]
fn what_was_made_is_selected_when_it_appears() {
    let mut view = view_of(5);
    let names = |all: &[&str]| all.iter().map(OsString::from).collect::<Vec<_>>();
    let at = |seconds| NOW.saturating_add(Duration::from_secs(seconds));
    let selected = |view: &FileView| -> Vec<OsString> {
        let rows = view.selected().into_iter().filter_map(|handle| view.folder().get(handle));
        rows.map(|row| row.name().to_owned()).collect()
    };
    view.select_names(names(&["file01.txt", "new1", "new2"]), NOW);
    assert_eq!(selected(&view), ["file01.txt"]);
    view.update([change(&[], &["new1"])], NOW);
    assert_eq!(selected(&view), ["file01.txt", "new1"]);
    view.update([change(&[], &["new2"])], at(1));
    assert_eq!(selected(&view), ["file01.txt", "new1", "new2"]);

    // Not any more after a while, nor when the user has gone on.
    view.select_names(names(&["file02.txt", "late"]), NOW);
    view.update([change(&[], &["other"])], at(5));
    view.update([change(&[], &["late"])], at(5));
    assert_eq!(selected(&view), ["file02.txt"]);
    view.select_names(names(&["file03.txt", "later"]), NOW);
    drop_did(view.key(Key::Home, NONE, NOW));
    view.update([change(&[], &["later"])], NOW);
    assert_eq!(selected(&view), ["Dir A"]);

    // However long the folder takes to load.
    let mut view = FileView::new(Folder::new(SortBy::Name, false), Mode::Compact);
    view.select_names(names(&["b"]), NOW);
    let part = |is_first, is_last, name: &str| Update::Chunk {
        is_first,
        is_last,
        is_live: true,
        free: None,
        rows: vec![row(name)],
    };
    view.update([part(true, false, "a")], at(100));
    view.update([part(false, true, "b")], at(200));
    assert_eq!(selected(&view), ["b"]);
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

    /// Every item in sight is found where it is drawn, and none is drawn over another.
    #[test]
    fn items_are_where_they_are_drawn(
        files in 0..400_u32,
        icons in prop::option::of(16..=256_u16),
        width in 0..900_i32,
        height in 0..500_i32,
        position in 0..9000_i64,
    ) {
        let mut view = view_of(files);
        view.set_mode(icons.map_or(Mode::Compact, Mode::Icons));
        lay_out(&mut view, width, height);
        view.scroll_to(position);
        let whole = Place { x: 0, y: 0, width, height };
        for item in view.items(whole) {
            let Place { x, y, width: w, height: h } = item.place;
            let last = |start: i32, length: i32| start.saturating_add(length).saturating_sub(1);
            for (x, y) in [(x, y), (last(x, w), last(y, h))] {
                if (0..width).contains(&x) && (0..height).contains(&y) {
                    prop_assert_eq!(view.item_at(x, y), Some(item.handle));
                }
            }
        }
        let scroll = view.scroll();
        prop_assert!(scroll.position == 0 || rest(scroll) >= 0);
    }

    /// A passing layout (a scrollbar that comes or goes) changes nothing, and what is first in
    /// sight stays in the first line through any other size.
    #[test]
    fn a_layout_does_not_scroll(
        position in 0..6000_i64,
        sizes in prop::collection::vec((100..900_i32, 40..500_i32), 1..6),
        is_icons in any::<bool>(),
    ) {
        let mut view = view_of(300);
        let mode = if is_icons { Mode::Icons(48) } else { Mode::Compact };
        view.set_mode(mode);
        lay_out(&mut view, 500, 160);
        view.scroll_to(position);
        let before = view.scroll();
        let first = everything(&view).first().map(|item| item.handle);
        let is_at_end = rest(before) <= 0;
        for (width, height) in sizes {
            lay_out(&mut view, width, height);
            let scroll = view.scroll();
            let whole = Place { x: 0, y: 0, width, height };
            if is_at_end {
                prop_assert!(rest(scroll) <= 0);
            } else if rest(scroll) > 0 {
                prop_assert!(view.items(whole).any(|item| Some(item.handle) == first));
            }
        }
        lay_out(&mut view, 500, 160);
        prop_assert_eq!(view.scroll(), before);
    }

    /// Whatever is pressed while files come and go, what is selected is there and shown.
    #[test]
    fn nothing_invisible_is_selected(
        acts in prop::collection::vec((0..12_u8, 0..500_i32, 0..160_i32, any::<bool>()), 1..60),
    ) {
        let mut view = view_of(20);
        for (act, x, y, is_held) in acts {
            let held = if is_held { SHIFT } else { NONE };
            let name = format!("file{x:02}.txt");
            match act {
                0 => drop_did(view.press(x, y, held, 1)),
                1 => drop_did(view.press(x, y, CTRL, 1)),
                2 => view.release(),
                3 => drop_did(view.press_menu(x, y)),
                4 => drop_did(view.key(Key::Down, held, NOW)),
                5 => drop_did(view.key(Key::PageUp, held, NOW)),
                6 => { view.update([change(&[], &[&name])], NOW); }
                7 | 8 => {
                    let gone = view.folder().from(usize::try_from(y % 20).unwrap_or(0)).next();
                    let gone = gone.map(|(_, row)| row.name().to_owned());
                    view.update([change(&[gone.unwrap_or_default().as_os_str()], &[])], NOW);
                }
                9 => { view.drag(); }
                10 => view.select_all(),
                _ => lay_out(&mut view, x, y),
            }
            let selected = view.selected();
            prop_assert_eq!(selected.len(), view.selected_len());
            prop_assert!(view.cursor().is_none_or(|cursor| view.folder().place(cursor).is_some()));
        }
    }
}
