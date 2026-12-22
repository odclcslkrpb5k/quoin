//! What of a folder is shown, selected and in sight, and what keys and clicks do to it.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::num::NonZeroU32;
use std::time::Duration;

use base::{GitFolder, GitState};
use logic::{SortBy, sort_key};

use crate::folder::{Changed, Folder, Handle, State};
use crate::grid::{Grid, Mode, Place, Sizes, Style};
use crate::row::{Row, Update};

/// What was typed to find a name is forgotten after this long without another letter.
const SEARCH_TIME: Duration = Duration::from_secs(1);
/// Files that were just made are waited for this long, to be selected.
const AWAITED: Duration = Duration::from_secs(2);
/// A drag this close to an edge scrolls that way.
const DRAG_EDGE: i32 = 24;
/// How far, each time.
const DRAG_STEP: i64 = 24;

/// How far to move the cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Item,
    /// The same place in the next column, or in the next row of icons.
    Line,
    Page,
    /// To the first or the last.
    End,
}

/// What moving the cursor does to the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selecting {
    /// Only where the cursor is now.
    Only,
    /// Everything from where the selection began.
    Range,
    Nothing,
}

/// Keys that are held down while something else happens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub ctrl: bool,
    pub shift: bool,
}

/// Keys that the view knows. Those with Alt aren't for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
    Enter,
    Menu,
    Escape,
    Backspace,
    Letter(char),
}

/// What came of a key or a click. After all but `Unused`, the view may look different.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Did {
    /// It is for somebody else.
    Unused,
    /// It was dealt with.
    Done,
    /// What is selected is to be opened.
    Open,
    /// A menu is to be shown for what is selected, or for the folder if nothing is.
    Menu,
    /// Nothing has the name that was typed.
    Missed,
}

/// Where what is dropped would go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropOn {
    /// Into the folder that is shown.
    Here,
    /// Into this one, which is in it.
    Folder(Handle),
}

/// For a scrollbar: `page` pixels of `length` are in sight, from `position` on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scroll {
    pub is_sideways: bool,
    pub length: i64,
    pub page: i64,
    pub position: i64,
    /// What one press on an arrow moves.
    pub step: i64,
}

/// An item to be drawn.
#[derive(Clone, Copy, Debug)]
pub struct Item<'a> {
    pub handle: Handle,
    pub row: &'a Row,
    pub place: Place,
    pub is_selected: bool,
    pub is_cursor: bool,
    /// It is open in an editor, from another machine.
    pub is_edited: bool,
    pub git: GitState,
    pub style: Style,
}

/// What is in sight, told by the content: a new size, or files that come and go, don't move it.
#[derive(Clone, Copy, Debug, Default)]
struct Anchor {
    /// The first item of the first line that shows.
    item: usize,
    /// How far the line begins before the edge.
    offset: i64,
    /// Everything is scrolled to the end, and is to stay there.
    is_at_end: bool,
}

/// How wide a name is, once it was measured.
#[derive(Clone, Copy, Debug, Default)]
struct Width {
    generation: Option<NonZeroU32>,
    style: Style,
    pixels: u16,
}

/// The left button is down on an item.
#[derive(Clone, Copy, Debug)]
struct Press {
    item: Handle,
    /// It was selected already, maybe with others. If this doesn't become a drag of them all, it
    /// alone is selected at the end.
    is_narrowing: bool,
}

/// A folder as it is shown.
#[derive(Debug)]
pub struct FileView {
    folder: Folder,
    mode: Mode,
    grid: Grid,
    /// The grid doesn't fit the folder any more: `layout` is to be called.
    is_stale: bool,
    widths: Vec<Width>,
    /// Which fonts the widths are for.
    fonts: Option<u64>,

    anchor: Anchor,
    position: i64,
    /// The next layout is to have this in sight.
    seek: Option<Handle>,

    selected: HashSet<Handle>,
    cursor: Option<Handle>,
    /// Where the cursor was last, for when its file is gone.
    cursor_place: usize,
    /// Where a range begins.
    range_from: Option<Handle>,
    press: Option<Press>,

    search: String,
    search_until: Duration,

    /// Names to select as soon as they are there, and until when they are waited for.
    awaited: Vec<OsString>,
    awaited_until: Duration,

    /// Names that are open in an editor, from another machine.
    edited: HashSet<OsString>,
    git: GitFolder,
}

impl FileView {
    #[must_use]
    pub fn new(folder: Folder, mode: Mode) -> Self {
        Self {
            folder,
            mode,
            grid: Grid::default(),
            is_stale: true,
            widths: Vec::new(),
            fonts: None,
            anchor: Anchor::default(),
            position: 0,
            seek: None,
            selected: HashSet::new(),
            cursor: None,
            cursor_place: 0,
            range_from: None,
            press: None,
            search: String::new(),
            search_until: Duration::ZERO,
            awaited: Vec::new(),
            awaited_until: Duration::ZERO,
            edited: HashSet::new(),
            git: GitFolder::default(),
        }
    }

    // ---- the folder

    #[must_use]
    pub fn folder(&self) -> &Folder {
        &self.folder
    }

    /// Shows another folder, from its start.
    pub fn open(&mut self, folder: Folder) {
        *self = Self::new(folder, self.mode);
    }

    /// Takes in what the folder's watcher said.
    pub fn update(&mut self, updates: impl IntoIterator<Item = Update>, now: Duration) -> Changed {
        let was_loading = self.folder.state() == &State::Loading;
        let changed = self.folder.update(updates, now);
        self.after_change(changed.rows);
        if was_loading {
            // The time to wait begins when all there is has been listed.
            self.awaited_until = now.saturating_add(AWAITED);
        }
        self.select_awaited(now);
        changed
    }

    /// The connection to the folder's machine ended.
    pub fn disconnect(&mut self, why: String, needs_login: bool, now: Duration) -> Changed {
        let changed = self.folder.disconnect(why, needs_login, now);
        self.after_change(changed.rows);
        changed
    }

    pub fn set_sort_by(&mut self, sort_by: SortBy) {
        let is_new = self.folder.set_sort_by(sort_by);
        self.after_change(is_new);
    }

    pub fn set_shows_hidden(&mut self, shows_hidden: bool) {
        let is_new = self.folder.set_shows_hidden(shows_hidden);
        self.after_change(is_new);
    }

    /// Rows came, went or moved. What is gone isn't selected any more, and the cursor stays near
    /// where it was.
    fn after_change(&mut self, is_changed: bool) {
        if !is_changed {
            return;
        }
        self.settle();
        self.is_stale = true;
        let folder = &self.folder;
        let is_shown = |handle: Handle| folder.place(handle).is_some();
        self.selected.retain(|&handle| is_shown(handle));
        if let Some(cursor) = self.cursor {
            if let Some(place) = folder.place(cursor) {
                self.cursor_place = place;
            } else {
                let place = self.cursor_place.min(folder.len().saturating_sub(1));
                self.cursor = folder.at(place).map(|(handle, _)| handle);
            }
        }
        self.range_from = self.range_from.filter(|&from| is_shown(from)).or(self.cursor);
        self.press = self.press.filter(|press| is_shown(press.item));
    }

    // ---- how names look

    /// Which names are open in an editor, from another machine.
    pub fn set_edited(&mut self, names: HashSet<OsString>) {
        if self.edited != names {
            self.edited = names;
            self.is_stale = true;
        }
    }

    /// What git says of the folder.
    pub fn set_git(&mut self, git: GitFolder) {
        // The summary has no part in how names look.
        self.is_stale |= self.git.names != git.names || self.git.others != git.others;
        self.git = git;
    }

    #[must_use]
    pub fn git(&self) -> &GitFolder {
        &self.git
    }

    fn git_state(&self, name: &OsStr) -> GitState {
        let names = &self.git.names;
        let found = names.binary_search_by(|(known, _)| known.as_os_str().cmp(name));
        found.ok().and_then(|at| names.get(at)).map_or(self.git.others, |&(_, state)| state)
    }

    fn style(&self, row: &Row) -> Style {
        // Asked for every name, as bold ones are wider: without a look at it where nothing can differ.
        if self.git.names.is_empty() && self.edited.is_empty() && self.git.others == GitState::None
        {
            return Style::Plain;
        }
        let name = row.name();
        let git = self.git_state(name);
        let is_bold = git > GitState::Ignored || self.edited.contains(name);
        match (is_bold, git == GitState::Ignored) {
            (false, false) => Style::Plain,
            (true, false) => Style::Bold,
            (false, true) => Style::Italic,
            (true, true) => Style::BoldItalic,
        }
    }

    // ---- places

    #[must_use]
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Shows items another way, with the cursor in sight.
    pub fn set_mode(&mut self, mode: Mode) {
        if self.mode != mode {
            self.mode = mode;
            self.is_stale = true;
            self.anchor = Anchor::default();
            self.seek = self.cursor;
        }
    }

    /// Is `layout` to be called before anything is drawn or clicked?
    #[must_use]
    pub fn is_stale(&self) -> bool {
        self.is_stale
    }

    /// Puts everything in its place. `fonts` is another number whenever `measure` would answer
    /// otherwise than before. What was in sight stays there, however often this is called.
    pub fn layout(
        &mut self,
        sizes: Sizes,
        fonts: u64,
        mut measure: impl FnMut(Style, &str) -> i32,
    ) {
        if self.fonts != Some(fonts) {
            self.widths.clear();
            self.fonts = Some(fonts);
        }
        let mut widths = std::mem::take(&mut self.widths);
        let mut rows = self.folder.from(0);
        // Compact asks for each name once, in order.
        let name_width = |_| {
            let Some((handle, row)) = rows.next() else { return 0 };
            let style = self.style(row);
            let (slot, generation) = handle.parts();
            if widths.len() <= slot {
                widths.resize(slot.saturating_add(1), Width::default());
            }
            let Some(kept) = widths.get_mut(slot) else { return 0 };
            if kept.generation != Some(generation) || kept.style != style {
                let pixels = u16::try_from(measure(style, &row.shown())).unwrap_or(u16::MAX);
                *kept = Width { generation: Some(generation), style, pixels };
            }
            kept.pixels.into()
        };
        let grid = Grid::new(self.mode, sizes, self.folder.len(), name_width);
        self.widths = widths;
        self.grid = grid;
        self.is_stale = false;
        self.position = self.anchored();
        if let Some(place) = self.seek.and_then(|handle| self.folder.place(handle)) {
            self.position = self.with_item(place);
        }
    }

    /// The position that the anchor stands for.
    fn anchored(&self) -> i64 {
        let line = self.anchor.item.checked_div(self.grid.per_line()).unwrap_or(0);
        let start = self.grid.line_start(line);
        let height = self.grid.line_start(line.saturating_add(1)).saturating_sub(start);
        // A line that got narrower is still in sight.
        let position = start.saturating_add(self.anchor.offset.min(height.saturating_sub(1)));
        let end = self.end();
        if self.anchor.is_at_end { end } else { position.clamp(0, end) }
    }

    /// The furthest position there is.
    fn end(&self) -> i64 {
        self.grid.length().saturating_sub(self.grid.page()).max(0)
    }

    /// The nearest position in which the whole line of an item is in sight, or its start.
    fn with_item(&self, item: usize) -> i64 {
        let line = item.checked_div(self.grid.per_line()).unwrap_or(0);
        let start = self.grid.line_start(line);
        let before_end =
            self.grid.line_start(line.saturating_add(1)).saturating_sub(self.grid.page());
        let position = if start < self.position {
            start
        } else if before_end > self.position {
            start.min(before_end)
        } else {
            self.position
        };
        position.clamp(0, self.end())
    }

    /// Notes what is in sight.
    fn note_anchor(&mut self) {
        let line = self.grid.line_at(self.position);
        self.anchor = Anchor {
            item: line.saturating_mul(self.grid.per_line()),
            offset: self.position.saturating_sub(self.grid.line_start(line)),
            is_at_end: self.position > 0 && self.position >= self.end(),
        };
    }

    /// What the last layout brought into sight is now where the view is. Not noted by the layout
    /// itself, which may be called again with less room.
    fn settle(&mut self) {
        if !self.is_stale && self.seek.take().is_some() {
            self.note_anchor();
        }
    }

    /// Brings an item into sight, now or with the next layout.
    fn show(&mut self, handle: Handle) {
        self.settle();
        if self.is_stale {
            self.seek = Some(handle);
        } else if let Some(place) = self.folder.place(handle) {
            self.position = self.with_item(place);
            self.note_anchor();
        }
    }

    #[must_use]
    pub fn scroll(&self) -> Scroll {
        Scroll {
            is_sideways: self.mode == Mode::Compact,
            length: self.grid.length(),
            page: self.grid.page(),
            position: self.position,
            step: self.grid.step(),
        }
    }

    /// Scrolls to a position, or to the nearest there is.
    pub fn scroll_to(&mut self, position: i64) {
        self.seek = None;
        if !self.is_stale {
            self.position = position.clamp(0, self.end());
            self.note_anchor();
        }
    }

    pub fn scroll_by(&mut self, pixels: i64) {
        self.scroll_to(self.position.saturating_add(pixels));
    }

    /// The item at a point. None before the layout that is due, as nobody has seen it yet.
    #[must_use]
    pub fn item_at(&self, x: i32, y: i32) -> Option<Handle> {
        if self.is_stale {
            return None;
        }
        let item = self.grid.item_at(x, y, self.position)?;
        self.folder.at(item).map(|(handle, _)| handle)
    }

    /// The items that may show in a part of the view.
    pub fn items(&self, part: Place) -> impl Iterator<Item = Item<'_>> {
        let (start, length) = match self.mode {
            Mode::Compact => (part.x, part.width),
            Mode::Icons(_) => (part.y, part.height),
        };
        let items = self.grid.in_part(start, start.saturating_add(length), self.position);
        items.filter_map(|item| {
            let (handle, row) = self.folder.at(item)?;
            Some(Item {
                handle,
                row,
                place: self.grid.place(item, self.position),
                is_selected: self.selected.contains(&handle),
                is_cursor: self.cursor == Some(handle),
                is_edited: self.edited.contains(row.name()),
                git: self.git_state(row.name()),
                style: self.style(row),
            })
        })
    }

    // ---- the selection

    #[must_use]
    pub fn cursor(&self) -> Option<Handle> {
        self.cursor
    }

    #[must_use]
    pub fn is_selected(&self, handle: Handle) -> bool {
        self.selected.contains(&handle)
    }

    #[must_use]
    pub fn selected_len(&self) -> usize {
        self.selected.len()
    }

    /// What is selected, in the order in which it is shown.
    #[must_use]
    pub fn selected(&self) -> Vec<Handle> {
        let mut places: Vec<_> = self
            .selected
            .iter()
            .filter_map(|&handle| Some((self.folder.place(handle)?, handle)))
            .collect();
        places.sort_unstable_by_key(|&(place, _)| place);
        places.into_iter().map(|(_, handle)| handle).collect()
    }

    fn set_cursor(&mut self, handle: Handle) {
        if let Some(place) = self.folder.place(handle) {
            self.cursor = Some(handle);
            self.cursor_place = place;
        }
    }

    /// Selects this alone, and shows it. Nothing if it isn't there any more.
    pub fn select_only(&mut self, handle: Handle) {
        self.select([handle]);
    }

    /// Selects those that are still there, and nothing else, and shows the first.
    pub fn select(&mut self, handles: impl IntoIterator<Item = Handle>) {
        let shown = handles.into_iter().filter(|&handle| self.folder.place(handle).is_some());
        let selected: HashSet<Handle> = shown.collect();
        let first = selected.iter().copied().min_by_key(|&handle| self.folder.place(handle));
        if let Some(first) = first {
            self.selected = selected;
            self.set_cursor(first);
            self.range_from = Some(first);
            self.show(first);
        }
    }

    /// Selects the files of these names, which may not be there yet: what was just pasted or renamed,
    /// and the folder that one came up from.
    pub fn select_names(&mut self, names: Vec<OsString>, now: Duration) {
        self.awaited = names;
        self.awaited_until = now.saturating_add(AWAITED);
        self.select_awaited(now);
    }

    fn select_awaited(&mut self, now: Duration) {
        if self.awaited.is_empty() {
            return;
        }
        let there: Vec<Handle> =
            self.awaited.iter().filter_map(|name| self.folder.find(name)).collect();
        if there.len() == self.awaited.len() || now > self.awaited_until {
            self.awaited.clear();
        }
        // Later ones join the others, unless something else was chosen meanwhile.
        if !there.is_empty() && !there.iter().all(|&handle| self.is_selected(handle)) {
            self.select(there);
        }
    }

    pub fn select_all(&mut self) {
        self.selected = self.folder.from(0).map(|(handle, _)| handle).collect();
    }

    pub fn unselect_all(&mut self) {
        self.selected.clear();
    }

    /// Selects everything from where the range began to `handle`.
    fn select_range(&mut self, handle: Handle) {
        let from = self.range_from.or(self.cursor).unwrap_or(handle);
        let places = self.folder.place(from).zip(self.folder.place(handle));
        if let Some((a, b)) = places {
            self.range_from = Some(from);
            let count = a.abs_diff(b).saturating_add(1);
            let range = self.folder.from(a.min(b)).take(count);
            self.selected = range.map(|(handle, _)| handle).collect();
        }
    }

    fn toggle(&mut self, handle: Handle) {
        if !self.selected.remove(&handle) {
            self.selected.insert(handle);
        }
        self.range_from = Some(handle);
    }

    /// Moves the cursor forward or back.
    pub fn move_cursor(&mut self, step: Step, is_forward: bool, selecting: Selecting) {
        let last = self.folder.len().saturating_sub(1);
        let far = match step {
            Step::Item => 1,
            Step::Line => self.grid.per_line(),
            Step::Page => self.grid.per_page(),
            Step::End => last,
        };
        let place = match self.cursor.and_then(|cursor| self.folder.place(cursor)) {
            Some(place) if is_forward => place.saturating_add(far).min(last),
            Some(place) => place.saturating_sub(far),
            None if is_forward && step == Step::End => last,
            None => 0,
        };
        let Some((handle, _)) = self.folder.at(place) else { return };
        match selecting {
            Selecting::Only => {
                self.selected = HashSet::from([handle]);
                self.range_from = Some(handle);
            }
            Selecting::Range => self.select_range(handle),
            Selecting::Nothing => {}
        }
        self.set_cursor(handle);
        self.show(handle);
    }

    // ---- the mouse

    /// The left button went down, for the `count`th time in a row.
    pub fn press(&mut self, x: i32, y: i32, held: Held, count: u8) -> Did {
        self.search.clear();
        self.awaited.clear();
        self.press = None;
        let Some(item) = self.item_at(x, y) else {
            if held == Held::default() {
                self.unselect_all();
            }
            return Did::Done;
        };
        if count > 1 {
            // Only what the first click selected: not if files moved in between.
            let is_same = held == Held::default() && self.cursor == Some(item);
            return if is_same && count == 2 { Did::Open } else { Did::Done };
        }
        let is_narrowing = held == Held::default() && self.is_selected(item);
        self.press = Some(Press { item, is_narrowing });
        if held.shift {
            self.select_range(item);
            self.set_cursor(item);
        } else if held.ctrl {
            self.toggle(item);
            self.set_cursor(item);
        } else if is_narrowing {
            self.set_cursor(item);
        } else {
            self.select_only(item);
        }
        Did::Done
    }

    /// The left button went up, and there was no drag.
    pub fn release(&mut self) {
        if let Some(press) = self.press.take()
            && press.is_narrowing
        {
            self.select_only(press.item);
        }
    }

    /// The button is no longer down for us, and nothing comes of the press: a menu opened, or the
    /// window lost the keyboard.
    pub fn cancel_press(&mut self) {
        self.press = None;
    }

    /// The pointer moved far enough with the button down. Gives the item that it went down on, if
    /// what is selected is to be dragged. No `release` follows.
    pub fn drag(&mut self) -> Option<Handle> {
        self.press.take().map(|press| press.item).filter(|&item| self.is_selected(item))
    }

    /// The right button went down.
    pub fn press_menu(&mut self, x: i32, y: i32) -> Did {
        self.search.clear();
        self.press = None;
        match self.item_at(x, y) {
            None => self.unselect_all(),
            Some(item) if !self.is_selected(item) => self.select_only(item),
            Some(_) => {}
        }
        Did::Menu
    }

    /// Where something would go if it were dropped there. What is dragged from this view can't go
    /// into itself, nor where it is already.
    #[must_use]
    pub fn drop_on(&self, x: i32, y: i32, is_from_here: bool) -> Option<DropOn> {
        if matches!(self.folder.state(), State::Failed(_)) {
            return None;
        }
        let item = self.item_at(x, y).filter(|&item| {
            let is_folder = self.folder.get(item).is_some_and(Row::is_folder);
            is_folder && !(is_from_here && self.is_selected(item))
        });
        item.map(DropOn::Folder).or((!is_from_here).then_some(DropOn::Here))
    }

    /// Scrolls a little if a drag is near an edge past which there is more. To be called every 40
    /// ms while something is over the view. True if it moved.
    pub fn scroll_for_drag(&mut self, x: i32, y: i32) -> bool {
        let along = if self.mode == Mode::Compact { x } else { y };
        let length = i32::try_from(self.grid.page()).unwrap_or(i32::MAX);
        let before = self.position;
        if along < DRAG_EDGE {
            self.scroll_by(DRAG_STEP.saturating_neg());
        } else if along > length.saturating_sub(DRAG_EDGE) {
            self.scroll_by(DRAG_STEP);
        }
        self.position != before
    }

    // ---- the keyboard

    pub fn key(&mut self, key: Key, held: Held, now: Duration) -> Did {
        self.forget_search(now);
        self.awaited.clear();
        let is_grid = self.mode != Mode::Compact;
        // Down is the next item in a column, and the next row of icons.
        let (vertical, sideways) =
            if is_grid { (Step::Line, Step::Item) } else { (Step::Item, Step::Line) };
        let (step, is_forward) = match key {
            Key::Up => (vertical, false),
            Key::Down => (vertical, true),
            Key::Left => (sideways, false),
            Key::Right => (sideways, true),
            Key::PageUp => (Step::Page, false),
            Key::PageDown => (Step::Page, true),
            Key::Home => (Step::End, false),
            Key::End => (Step::End, true),
            Key::Enter => return self.enter(),
            Key::Menu => {
                self.search.clear();
                return Did::Menu;
            }
            Key::Escape if self.search.is_empty() => return Did::Unused,
            Key::Escape => {
                self.search.clear();
                return Did::Done;
            }
            Key::Backspace => {
                if self.search.pop().is_none() {
                    return Did::Unused;
                }
                self.search_until = now.saturating_add(SEARCH_TIME);
                return self.find_typed();
            }
            Key::Letter(letter) => return self.letter(letter, held, now),
        };
        self.search.clear();
        let selecting = match held {
            Held { shift: true, .. } => Selecting::Range,
            Held { ctrl: true, .. } => Selecting::Nothing,
            Held { .. } => Selecting::Only,
        };
        self.move_cursor(step, is_forward, selecting);
        Did::Done
    }

    fn enter(&mut self) -> Did {
        self.search.clear();
        if self.selected.is_empty()
            && let Some(cursor) = self.cursor
        {
            self.select_only(cursor);
        }
        if self.selected.is_empty() { Did::Done } else { Did::Open }
    }

    fn letter(&mut self, letter: char, held: Held, now: Duration) -> Did {
        // In the middle of a name, a space is a part of it.
        if letter == ' ' && (self.search.is_empty() || held.ctrl) {
            if let Some(cursor) = self.cursor {
                self.toggle(cursor);
            }
            return Did::Done;
        }
        if held.ctrl {
            if letter.eq_ignore_ascii_case(&'a') {
                self.select_all();
                return Did::Done;
            }
            return Did::Unused;
        }
        if letter.is_control() {
            return Did::Unused;
        }
        self.search.push(letter);
        self.search_until = now.saturating_add(SEARCH_TIME);
        self.find_typed()
    }

    /// What was typed to find a name.
    #[must_use]
    pub fn search(&self) -> &str {
        &self.search
    }

    /// When the search is over if nothing else is typed. None if there is none.
    #[must_use]
    pub fn search_until(&self) -> Option<Duration> {
        (!self.search.is_empty()).then_some(self.search_until)
    }

    /// Ends the search if its time is over.
    pub fn forget_search(&mut self, now: Duration) {
        if now >= self.search_until {
            self.search.clear();
        }
    }

    /// Goes to the first name that begins as was typed.
    fn find_typed(&mut self) -> Did {
        if self.search.is_empty() {
            return Did::Done;
        }
        let key = sort_key(&self.search);
        let found = self.folder.from(0).find(|(_, row)| row.key().starts_with(key.as_bytes()));
        match found.map(|(handle, _)| handle) {
            Some(handle) => {
                self.select_only(handle);
                Did::Done
            }
            None => Did::Missed,
        }
    }
}
