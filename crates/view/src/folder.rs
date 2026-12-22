//! A folder's contents, kept up to date, filtered and sorted.
//!
//! What is outside refers to a row by its `Handle`, never by its place, which changes whenever
//! something is created or deleted. A handle to a row that is gone finds nothing: never another file
//! that took its place, which is what would make "Delete" delete the wrong one.

use std::cmp::{Ordering, Reverse};
use std::ffi::OsStr;
use std::num::NonZeroU32;
use std::time::Duration;

use logic::{SortBy, natural_compare, natural_start};

use crate::names::Names;
use crate::row::{Row, Update};

/// While a folder is still being read, what was read is sorted again at most this often. The first
/// part is shown at once.
const LOADING_REFRESH: Duration = Duration::from_millis(100);
/// Up to this many changes are put in their places one by one. Above that it is quicker to sort
/// everything.
const FEW_CHANGES: usize = 64;

/// A row, as long as it is there. Only for the folder that gave it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Handle {
    slot: u32,
    /// How often the slot was used, so that a handle to what was in it before finds nothing.
    generation: NonZeroU32,
}

impl Handle {
    /// Where something about the row can be kept, and what tells it from the slot's other rows.
    pub(crate) fn parts(self) -> (usize, NonZeroU32) {
        (index(self.slot), self.generation)
    }
}

/// How reading the folder goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// The first listing is still arriving. Some of it may be there.
    Loading,
    Ready,
    /// It can't be read: an errno.
    Failed(u16),
    /// It was deleted, moved, or is on a disk that was removed. The rows are the last known.
    Gone,
    /// It is on another machine and the connection ended. The rows are the last known, and a new
    /// listing takes their place when it is back: handles to what is still there go on.
    Disconnected {
        /// In a line.
        why: String,
        /// Logging in once in a terminal may help.
        needs_login: bool,
    },
}

/// What an update changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Changed {
    /// Rows, or their order.
    pub rows: bool,
    pub state: bool,
}

#[derive(Clone, Debug)]
struct Slot {
    row: Option<Row>,
    generation: NonZeroU32,
    /// The listing that last had this row.
    seen: u32,
    /// Its place in the order, counted from 1, if it is shown.
    nth: Option<NonZeroU32>,
    /// It changed since the order was last right.
    is_touched: bool,
}

impl Slot {
    fn place(&self) -> Option<usize> {
        self.nth.map(|nth| index(nth.get()).saturating_sub(1))
    }
}

/// The rows of one folder.
#[derive(Clone, Debug)]
pub struct Folder {
    state: State,
    is_live: bool,
    free: Option<u64>,
    sort_by: SortBy,
    shows_hidden: bool,
    slots: Vec<Slot>,
    /// Slots with nothing in them.
    unused: Vec<u32>,
    names: Names,
    /// The slots shown, in order.
    order: Vec<u32>,
    /// Slots that changed since the order was last right.
    touched: Vec<u32>,
    /// The listing now arriving, or the last one.
    listing: u32,
    /// When the order was last made right; None before the first time.
    ordered_at: Option<Duration>,
}

fn index(number: u32) -> usize {
    // Quoin is only built for 64 bits.
    usize::try_from(number).unwrap_or(usize::MAX)
}

/// What says where a row belongs, gathered in one place: sorting looks at it many times.
#[derive(Clone, Copy, Debug)]
struct Rank<'a> {
    is_file: bool,
    slot: u32,
    /// What the user sorts by, if it isn't the name.
    choice: Reverse<u64>,
    /// The name's beginning, which settles most.
    start: u128,
    key: &'a [u8],
}

impl<'a> Rank<'a> {
    fn new(row: &'a Row, slot: u32, sort_by: SortBy) -> Self {
        let choice = match sort_by {
            SortBy::Name => 0,
            // From the least to the greatest, as numbers without a sign.
            SortBy::Modified => row.mtime_ns.cast_unsigned() ^ i64::MIN.cast_unsigned(),
            // A folder's size says nothing.
            SortBy::Size if row.is_folder() => 0,
            SortBy::Size => row.size,
        };
        let key = row.key();
        Self {
            is_file: !row.is_folder(),
            slot,
            choice: Reverse(choice),
            start: natural_start(key),
            key,
        }
    }

    /// The order of two rows, or none if it takes their names: no two in a folder have the same.
    fn compare(&self, other: &Self) -> Ordering {
        (self.is_file, self.choice, self.start)
            .cmp(&(other.is_file, other.choice, other.start))
            .then_with(|| natural_compare(self.key, other.key))
    }
}

impl Folder {
    /// With nothing in it yet.
    #[must_use]
    pub fn new(sort_by: SortBy, shows_hidden: bool) -> Self {
        Self {
            state: State::Loading,
            is_live: false,
            free: None,
            sort_by,
            shows_hidden,
            slots: Vec::new(),
            unused: Vec::new(),
            names: Names::default(),
            order: Vec::new(),
            touched: Vec::new(),
            listing: 0,
            ordered_at: None,
        }
    }

    #[must_use]
    pub fn state(&self) -> &State {
        &self.state
    }

    /// Are changes told as they happen?
    #[must_use]
    pub fn is_live(&self) -> bool {
        self.is_live
    }

    /// Bytes that the user could still write there, if known.
    #[must_use]
    pub fn free(&self) -> Option<u64> {
        self.free
    }

    #[must_use]
    pub fn sort_by(&self) -> SortBy {
        self.sort_by
    }

    #[must_use]
    pub fn shows_hidden(&self) -> bool {
        self.shows_hidden
    }

    /// How many rows there are with the hidden ones.
    #[must_use]
    pub fn len_with_hidden(&self) -> usize {
        self.names.len()
    }

    /// How many rows are shown.
    #[must_use]
    pub fn len(&self) -> usize {
        self.order.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    fn slot(&self, slot: u32) -> Option<&Slot> {
        self.slots.get(index(slot))
    }

    fn row(&self, slot: u32) -> Option<&Row> {
        self.slot(slot)?.row.as_ref()
    }

    fn handle(&self, slot: u32) -> Option<Handle> {
        Some(Handle { slot, generation: self.slot(slot)?.generation })
    }

    fn resolve(&self, handle: Handle) -> Option<&Slot> {
        self.slot(handle.slot).filter(|slot| slot.generation == handle.generation)
    }

    /// The row, if it is still there.
    #[must_use]
    pub fn get(&self, handle: Handle) -> Option<&Row> {
        self.resolve(handle)?.row.as_ref()
    }

    /// What is shown at `place`.
    #[must_use]
    pub fn at(&self, place: usize) -> Option<(Handle, &Row)> {
        let slot = *self.order.get(place)?;
        Some((self.handle(slot)?, self.row(slot)?))
    }

    /// Everything shown from `place` on, in order.
    pub fn from(&self, place: usize) -> impl Iterator<Item = (Handle, &Row)> {
        let slots = self.order.iter().skip(place);
        slots.filter_map(|&slot| Some((self.handle(slot)?, self.row(slot)?)))
    }

    /// Where it is shown, if it is.
    #[must_use]
    pub fn place(&self, handle: Handle) -> Option<usize> {
        self.resolve(handle)?.place()
    }

    fn find_slot(&self, name: &OsStr) -> Option<u32> {
        let is_at = |slot| self.row(slot).is_some_and(|row| row.name() == name);
        self.names.get(name, is_at)
    }

    /// The row called `name`, shown or not.
    #[must_use]
    pub fn find(&self, name: &OsStr) -> Option<Handle> {
        self.handle(self.find_slot(name)?)
    }

    fn touch(&mut self, number: u32) {
        if let Some(slot) = self.slots.get_mut(index(number))
            && !slot.is_touched
        {
            slot.is_touched = true;
            self.touched.push(number);
        }
    }

    fn put(&mut self, row: Row) {
        let known = self.find_slot(row.name());
        let number = known.or_else(|| self.unused.pop()).unwrap_or_else(|| {
            // Four thousand million rows would not fit in memory.
            let number = u32::try_from(self.slots.len()).unwrap_or(u32::MAX);
            self.slots.push(Slot {
                row: None,
                generation: NonZeroU32::MIN,
                seen: 0,
                nth: None,
                is_touched: false,
            });
            number
        });
        if known.is_none() {
            self.names.add(row.name(), number);
        }
        if let Some(slot) = self.slots.get_mut(index(number)) {
            slot.row = Some(row);
            slot.seen = self.listing;
        }
        self.touch(number);
    }

    fn take_out(&mut self, number: u32) {
        let Some(slot) = self.slots.get_mut(index(number)) else { return };
        let Some(row) = slot.row.take() else { return };
        slot.generation = slot.generation.checked_add(1).unwrap_or(NonZeroU32::MIN);
        self.names.remove(row.name(), number);
        self.unused.push(number);
        self.touch(number);
        // The order has a hole now, and may not wait.
        self.ordered_at = None;
    }

    /// What the newest listing didn't have is no longer there.
    fn take_out_unseen(&mut self) {
        let unseen: Vec<u32> = (0..)
            .zip(&self.slots)
            .filter(|(_, slot)| slot.row.is_some() && slot.seen != self.listing)
            .map(|(number, _)| number)
            .collect();
        for number in unseen {
            self.take_out(number);
        }
    }

    /// Takes one update in, without putting the order right. Gives the state that follows.
    fn take_in(&mut self, update: Update) -> Option<State> {
        match update {
            Update::Chunk { is_first, is_last, is_live, free, rows } => {
                if is_first {
                    self.listing = self.listing.wrapping_add(1);
                    self.is_live = is_live;
                }
                self.free = free.or(self.free);
                for row in rows {
                    self.put(row);
                }
                if is_last {
                    self.take_out_unseen();
                }
                is_last.then_some(State::Ready)
            }
            Update::Change { free, removed, rows } => {
                self.free = free.or(self.free);
                for name in removed {
                    if let Some(number) = self.find_slot(&name) {
                        self.take_out(number);
                    }
                }
                for row in rows {
                    self.put(row);
                }
                None
            }
            Update::Failed(errno) => {
                self.is_live = false;
                Some(State::Failed(errno))
            }
            Update::Gone => {
                self.is_live = false;
                Some(State::Gone)
            }
        }
    }

    /// Takes in what arrived, all at once. `now` is any clock that doesn't go back.
    pub fn update(&mut self, updates: impl IntoIterator<Item = Update>, now: Duration) -> Changed {
        let free = self.free;
        let mut state = None;
        for update in updates {
            state = self.take_in(update).or(state);
        }
        let is_new = state.as_ref().is_some_and(|state| *state != self.state);
        if let Some(state) = state {
            self.state = state;
        }
        // Only while loading may the order wait, and not after something was taken out.
        let is_soon = |at: Duration| now.saturating_sub(at) < LOADING_REFRESH;
        let may_wait = self.state == State::Loading && self.ordered_at.is_some_and(is_soon);
        let is_changed = !self.touched.is_empty() && !may_wait;
        if is_changed {
            self.put_in_order(now);
        }
        Changed { rows: is_changed || free != self.free, state: is_new }
    }

    /// The connection to the folder's machine ended.
    pub fn disconnect(&mut self, why: String, needs_login: bool, now: Duration) -> Changed {
        self.is_live = false;
        let state = State::Disconnected { why, needs_login };
        let is_new = state != self.state;
        self.state = state;
        let is_changed = !self.touched.is_empty();
        if is_changed {
            self.put_in_order(now);
        }
        Changed { rows: is_changed, state: is_new }
    }

    /// Sorts by something else. False if that changes nothing.
    pub fn set_sort_by(&mut self, sort_by: SortBy) -> bool {
        let is_new = self.sort_by != sort_by;
        self.sort_by = sort_by;
        if is_new {
            self.sort_all();
        }
        is_new
    }

    /// Shows hidden files or not. False if that changes nothing.
    pub fn set_shows_hidden(&mut self, shows_hidden: bool) -> bool {
        let is_new = self.shows_hidden != shows_hidden;
        self.shows_hidden = shows_hidden;
        if is_new {
            self.sort_all();
        }
        is_new
    }

    fn put_in_order(&mut self, now: Duration) {
        if self.touched.len() > FEW_CHANGES {
            self.sort_all();
        } else {
            self.sort_touched();
        }
        self.ordered_at = Some(now);
    }

    /// Is it to be shown?
    fn is_shown(&self, row: &Row) -> bool {
        self.shows_hidden || !row.is_hidden()
    }

    /// Everything that is to be shown, in order.
    fn sorted(&self) -> Vec<u32> {
        // First what has an order already, as sorting is quick where little is out of place.
        let ordered = self.order.iter().filter_map(|&number| Some((self.slot(number)?, number)));
        let others = self.slots.iter().zip(0..).filter(|(slot, _)| slot.nth.is_none());
        let rows = ordered.chain(others).filter_map(|(slot, number)| {
            let row = slot.row.as_ref().filter(|row| self.is_shown(row))?;
            Some(Rank::new(row, number, self.sort_by))
        });
        let mut ranks: Vec<Rank<'_>> = rows.collect();
        ranks.sort_by(|a, b| self.compare(a, b));
        ranks.into_iter().map(|rank| rank.slot).collect()
    }

    /// The order of two rows. Total, as no two have the same name.
    fn compare(&self, a: &Rank<'_>, b: &Rank<'_>) -> Ordering {
        let name = |rank: &Rank<'_>| self.row(rank.slot).map(Row::name);
        a.compare(b).then_with(|| name(a).cmp(&name(b)))
    }

    fn sort_all(&mut self) {
        self.order = self.sorted();
        for slot in &mut self.slots {
            slot.nth = None;
            slot.is_touched = false;
        }
        self.touched.clear();
        self.note_places(0);
    }

    /// Writes down where every row from `first` on is.
    fn note_places(&mut self, first: usize) {
        for (before, &number) in (0..).zip(&self.order).skip(first) {
            if let Some(slot) = self.slots.get_mut(index(number)) {
                slot.nth = Some(NonZeroU32::MIN.saturating_add(before));
            }
        }
    }

    /// Takes the rows that changed out of the order, and puts each where it belongs.
    fn sort_touched(&mut self) {
        let touched = std::mem::take(&mut self.touched);
        let mut places = Vec::with_capacity(touched.len());
        for &number in &touched {
            if let Some(slot) = self.slots.get_mut(index(number)) {
                slot.is_touched = false;
                places.extend(slot.place());
                slot.nth = None;
            }
        }
        // From the last on, so that those still to come stay where they are.
        places.sort_unstable();
        for &place in places.iter().rev() {
            if place < self.order.len() {
                self.order.remove(place);
            }
        }
        let mut first = places.first().copied().unwrap_or(self.order.len());
        for &number in &touched {
            let row = self.row(number).filter(|row| self.is_shown(row));
            let Some(row) = row else { continue };
            let rank = Rank::new(row, number, self.sort_by);
            let place = self.order.partition_point(|&other| {
                self.row(other).is_some_and(|row| {
                    self.compare(&Rank::new(row, other, self.sort_by), &rank).is_lt()
                })
            });
            self.order.insert(place, number);
            first = first.min(place);
        }
        self.note_places(first);
    }

    /// Is everything as it would be if it were sorted anew? For tests: what is kept step by step
    /// must never differ.
    #[must_use]
    pub fn is_consistent(&self) -> bool {
        let places_fit = (0..).zip(&self.slots).all(|(number, slot)| match slot.place() {
            Some(place) => slot.row.is_some() && self.order.get(place) == Some(&number),
            None => slot.row.as_ref().is_none_or(|row| !self.is_shown(row)),
        });
        let rows = self.slots.iter().filter(|slot| slot.row.is_some()).count();
        let is_waiting = self.state == State::Loading && !self.touched.is_empty();
        rows == self.names.len() && (is_waiting || (places_fit && self.order == self.sorted()))
    }
}
