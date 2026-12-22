//! The folder's rows: their order, and handles that never lead to another file.
//! The scenarios are those of the C version's tests/test-dirmodel.c.

#![expect(clippy::expect_used, reason = "a test's own helpers may fail the test")]

use std::ffi::{OsStr, OsString};
use std::time::Duration;

use base::{Entry, EntryKind};
use logic::{SortBy, TypeTable, TypeTableBuilder};
use proptest::prelude::*;
use view::{Changed, Folder, Handle, Row, State, Update};

/// A moment.
const NOW: Duration = Duration::from_secs(100);

fn types() -> TypeTable {
    let mut types = TypeTableBuilder::new();
    types.add(b"txt", "text/plain", 50, false);
    types.finish()
}

/// "name" is a file, "name/" a folder.
fn row(name: &str, size: u64, mtime_ns: i64) -> Row {
    let (name, kind) =
        name.strip_suffix('/').map_or((name, EntryKind::File), |name| (name, EntryKind::Folder));
    let entry = Entry {
        name: name.into(),
        kind,
        is_link: false,
        is_unreadable: false,
        is_executable: false,
        size,
        mtime_ns,
    };
    Row::new(entry, &types())
}

fn rows(names: &[&str]) -> Vec<Row> {
    names.iter().map(|name| row(name, 0, 0)).collect()
}

fn chunk(is_first: bool, is_last: bool, rows: Vec<Row>) -> Update {
    Update::Chunk { is_first, is_last, is_live: true, free: None, rows }
}

fn change(removed: &[&str], rows: Vec<Row>) -> Update {
    Update::Change { free: None, removed: removed.iter().map(OsString::from).collect(), rows }
}

fn listed(rows: Vec<Row>) -> Folder {
    let mut folder = Folder::new(SortBy::Name, false);
    folder.update([chunk(true, true, rows)], NOW);
    folder
}

fn shown(folder: &Folder) -> String {
    assert!(folder.is_consistent(), "what is kept step by step differs from sorting anew");
    let names = folder.from(0).map(|(_, row)| {
        let end = if row.is_folder() { "/" } else { "" };
        [&row.shown(), end].concat()
    });
    names.collect::<Vec<_>>().join(" ")
}

fn find(folder: &Folder, name: &str) -> Handle {
    folder.find(OsStr::new(name)).expect("it is there")
}

#[test]
fn a_row_knows_its_name_and_key() {
    let same = row("abc", 0, 0);
    assert_eq!((same.name(), same.key()), (OsStr::new("abc"), b"abc".as_slice()));
    let other = row("ÄB", 0, 0);
    assert_eq!(other.name(), OsStr::new("ÄB"));
    assert_eq!(other.key(), logic::sort_key("ÄB").as_bytes());
    let hidden = [".a", "a~", "a", "a.b"].map(|name| row(name, 0, 0).is_hidden());
    assert_eq!(hidden, [true, true, false, false]);
    assert!(size_of::<Row>() <= 40, "there are hundreds of thousands: {}", size_of::<Row>());
}

#[test]
fn by_name_folders_come_first() {
    let names = ["file10", "File2", "zeta/", "Alpha/", "a.txt", ".hidden", "backup~"];
    let mut folder = listed(rows(&names));
    assert_eq!(folder.state(), &State::Ready);
    assert_eq!((folder.len_with_hidden(), folder.len()), (7, 5));
    assert_eq!(shown(&folder), "Alpha/ zeta/ a.txt File2 file10");
    assert!(folder.set_shows_hidden(true));
    assert_eq!(shown(&folder), "Alpha/ zeta/ .hidden a.txt backup~ File2 file10");
    assert!(!folder.set_shows_hidden(true), "nothing new");
}

#[test]
fn by_time_the_newest_come_first() {
    let names = [("old", 1), ("dir1/", 9), ("mid", 2), ("dir2/", 9), ("new", 3)];
    let mut folder = listed(names.map(|(name, mtime)| row(name, 0, mtime)).into());
    assert!(folder.set_sort_by(SortBy::Modified));
    assert_eq!(shown(&folder), "dir1/ dir2/ new mid old");
}

#[test]
fn by_size_the_largest_come_first() {
    let names = [("small", 10), ("zdir/", 9999), ("big", 5000), ("adir/", 1), ("same-b", 10)];
    let mut folder = listed(names.map(|(name, size)| row(name, size, 0)).into());
    folder.set_sort_by(SortBy::Size);
    assert_eq!(shown(&folder), "adir/ zdir/ big same-b small");
    // One that grows moves up.
    folder.update([change(&[], vec![row("small", 6000, 0)])], NOW);
    assert_eq!(shown(&folder), "adir/ zdir/ small big same-b");
}

#[test]
fn a_handle_never_leads_to_another_file() {
    let mut folder = listed(rows(&["a", "b", "c"]));
    let b = find(&folder, "b");
    assert_eq!(folder.place(b), Some(1));
    folder.update([change(&["b"], vec![])], NOW);
    assert_eq!((folder.get(b), folder.place(b)), (None, None));
    // The next one gets its slot.
    folder.update([change(&[], rows(&["bb"]))], NOW);
    assert_eq!((folder.get(b), folder.place(b)), (None, None));
    assert_eq!(folder.place(find(&folder, "bb")), Some(1));
    // Nor when it comes back: it may be another file.
    folder.update([change(&["bb"], rows(&["b"]))], NOW);
    assert_eq!(folder.get(b), None);
    assert_eq!(folder.find(OsStr::new("nope")), None);
}

#[test]
fn a_handle_outlives_a_change_and_a_new_listing() {
    let mut folder = listed(rows(&["keep", "drop"]));
    let [keep, drop] = ["keep", "drop"].map(|name| find(&folder, name));
    folder.update([change(&[], vec![row("keep", 7, 999)])], NOW);
    assert_eq!(folder.get(keep).map(|row| row.mtime_ns), Some(999));
    // Everything stays until the new listing is whole.
    folder.update([chunk(true, false, rows(&["keep"]))], NOW);
    assert!(folder.get(drop).is_some());
    folder.update([chunk(false, true, rows(&["new"]))], NOW);
    assert!(folder.get(keep).is_some() && folder.get(drop).is_none());
    assert_eq!(shown(&folder), "keep new");
}

#[test]
fn the_last_of_two_with_a_name_counts() {
    let folder = listed(vec![row("x", 0, 1), row("x", 0, 2)]);
    assert_eq!(folder.len_with_hidden(), 1);
    assert_eq!(folder.get(find(&folder, "x")).map(|row| row.mtime_ns), Some(2));
}

#[test]
fn what_was_known_stays_when_the_folder_is_lost() {
    let mut folder = Folder::new(SortBy::Name, false);
    let changed = folder.update([Update::Failed(13)], NOW);
    assert_eq!((folder.state(), changed.state), (&State::Failed(13), true));

    let mut folder = listed(rows(&["a"]));
    assert!(folder.is_live());
    folder.update([Update::Gone], NOW);
    assert_eq!((folder.state(), folder.is_live(), folder.len()), (&State::Gone, false, 1));

    // Another machine: back again with the same handles.
    let mut folder = listed(rows(&["a", "b"]));
    let a = find(&folder, "a");
    assert!(folder.disconnect("The connection ended".to_owned(), false, NOW).state);
    assert!(folder.get(a).is_some());
    folder.update([chunk(true, true, rows(&["a"]))], NOW);
    assert_eq!((folder.state(), folder.len()), (&State::Ready, 1));
    assert!(folder.get(a).is_some());
}

#[test]
fn a_large_folder_is_sorted_now_and_then_while_it_loads() {
    let mut folder = Folder::new(SortBy::Name, false);
    let at = |ms| NOW.saturating_add(Duration::from_millis(ms));
    let rows_changed = |changed: Changed| changed.rows;
    assert!(rows_changed(folder.update([chunk(true, false, rows(&["b"]))], at(0))));
    assert!(!rows_changed(folder.update([chunk(false, false, rows(&["a"]))], at(50))));
    assert_eq!(folder.len(), 1);
    assert!(rows_changed(folder.update([chunk(false, false, rows(&["c"]))], at(101))));
    assert_eq!(shown(&folder), "a b c");
    // Something taken out can't wait: there would be a hole.
    assert!(rows_changed(folder.update([change(&["b"], vec![])], at(110))));
    assert_eq!(shown(&folder), "a c");
    // Nor can the end.
    let changed = folder.update([chunk(false, true, rows(&["d"]))], at(111));
    assert_eq!(changed, Changed { rows: true, state: true });
    // What the listing brought, which is all but "b" that came and went.
    assert_eq!(shown(&folder), "a c d");
}

#[test]
fn free_space_is_told() {
    let mut folder = listed(vec![]);
    let update = |free| Update::Change { free, removed: vec![], rows: vec![] };
    assert!(folder.update([update(Some(5))], NOW).rows);
    assert_eq!(folder.update([update(Some(5)), update(None)], NOW), Changed::default());
    assert_eq!(folder.free(), Some(5));
}

fn a_name() -> impl Strategy<Value = String> {
    let stems = ["a", "B", "file", "File", "x10", "x9", ".h", "dir/", "ä"];
    let stems = prop::sample::select(stems.to_vec());
    (stems, 0..60_u32).prop_map(|(stem, n)| match stem.strip_suffix('/') {
        Some(stem) => format!("{stem}{n}/"),
        None => format!("{stem}{n}"),
    })
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

    /// Small changes are put in place one by one, large ones sorted: always as if sorted anew, and
    /// every handle gives its own file or nothing.
    #[test]
    fn any_changes_keep_the_order_and_the_handles(
        changes in prop::collection::vec(
            (prop::collection::vec((a_name(), any::<bool>(), 0..5_i64), 1..200), 0..30_u8),
            1..20,
        ),
    ) {
        let mut folder = listed(vec![]);
        let mut known: Vec<(Handle, OsString)> = Vec::new();
        for (names, choice) in changes {
            let few = if choice < 20 { 4 } else { names.len() };
            let (gone, new): (Vec<_>, Vec<_>) =
                names.iter().take(few).partition(|(_, is_gone, _)| *is_gone);
            let gone: Vec<&str> =
                gone.iter().map(|(name, ..)| name.trim_end_matches('/')).collect();
            let new = new.iter().map(|(name, _, time)| row(name, 0, *time)).collect();
            folder.update([change(&gone, new)], NOW);
            match choice {
                0 => { folder.set_shows_hidden(!folder.shows_hidden()); }
                1 => { folder.set_sort_by(SortBy::Modified); }
                2 => { folder.set_sort_by(SortBy::Name); }
                _ => {}
            }
            prop_assert!(folder.is_consistent());
            for (handle, name) in &known {
                prop_assert!(folder.get(*handle).is_none_or(|row| row.name() == name));
            }
            known.extend(folder.from(0).map(|(handle, row)| (handle, row.name().to_owned())));
            known.truncate(2_000);
        }
    }
}
