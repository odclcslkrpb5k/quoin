//! Where each item is: columns side by side (Compact), or rows of equal cells (Icons).
//!
//! The content is one line of pixels in the direction in which it scrolls, cut into lines of
//! items: columns in Compact, rows in Icons.

use std::ops::Range;

/// Around an item in Compact, left and right.
const PAD_X: i32 = 4;
/// Around an item in Compact, above and below.
const PAD_Y: i32 = 1;
/// The icons in Compact.
const SMALL_ICON: i32 = 16;
/// Between an icon and its name.
const ICON_GAP: i32 = 4;
/// No column is narrower.
const MIN_COLUMN: i32 = 48;
/// Nor cut before this, however small the window is.
const MIN_COLUMN_MAX: i32 = 240;
/// Around an icon and its name in Icons, above and below.
const CELL_PAD: i32 = 4;
/// A cell in Icons is at least this much wider than its icon.
const LABEL_WIDTH: i32 = 56;

/// How a name is written: bold while it is edited or changed in git, italic if git ignores it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Style {
    #[default]
    Plain,
    Bold,
    Italic,
    BoldItalic,
}

/// How items are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Small icons with the names beside them, in columns. It scrolls sideways.
    #[default]
    Compact,
    /// Icons of this many pixels with the names below, in rows. It scrolls down.
    Icons(u16),
}

impl Mode {
    /// How large the icons are.
    #[must_use]
    pub fn icon(self) -> i32 {
        match self {
            Self::Compact => SMALL_ICON,
            Self::Icons(size) => size.into(),
        }
    }
}

/// The room there is, and how high a line of text is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sizes {
    pub width: i32,
    pub height: i32,
    pub text_height: i32,
}

/// Where an item is, in the view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// The items' places. It knows how many there are, and nothing else of them.
#[derive(Clone, Debug, Default)]
pub(crate) struct Grid {
    mode: Mode,
    sizes: Sizes,
    len: usize,
    /// Items in one line.
    per_line: usize,
    /// Compact: how high an item is. Icons: how wide.
    across: i32,
    /// Compact: where each column begins, and where the last ends. Icons: empty.
    columns: Vec<i64>,
    /// Icons: how high a row is.
    cell_height: i32,
}

fn wide(number: usize) -> i64 {
    i64::try_from(number).unwrap_or(i64::MAX)
}

/// Pixels in the view, from ones in the content.
fn narrow(number: i64) -> i32 {
    i32::try_from(number).unwrap_or(if number < 0 { i32::MIN } else { i32::MAX })
}

/// How often `part` goes into `whole`, at least once.
fn fits(whole: i32, part: i32) -> usize {
    let times = whole.checked_div(part).unwrap_or(1).max(1);
    usize::try_from(times).unwrap_or(1)
}

impl Grid {
    /// Puts `len` items in their places. `name_width` says how wide a name is.
    pub(crate) fn new(
        mode: Mode,
        sizes: Sizes,
        len: usize,
        mut name_width: impl FnMut(usize) -> i32,
    ) -> Self {
        let mut grid = Self { mode, sizes, len, ..Self::default() };
        let text = sizes.text_height.max(1);
        match mode {
            Mode::Icons(_) => {
                let icon = mode.icon();
                grid.across = icon.saturating_add(icon.max(LABEL_WIDTH));
                grid.per_line = fits(sizes.width, grid.across);
                grid.cell_height = icon
                    .saturating_add(ICON_GAP.saturating_add(CELL_PAD.saturating_mul(2)))
                    .saturating_add(text.saturating_mul(2));
            }
            Mode::Compact => {
                grid.across = text.max(SMALL_ICON).saturating_add(PAD_Y.saturating_mul(2));
                grid.per_line = fits(sizes.height, grid.across);
                let most = (sizes.width.saturating_mul(2) / 3).max(MIN_COLUMN_MAX);
                let count = len.div_ceil(grid.per_line);
                grid.columns.reserve_exact(count.saturating_add(1));
                grid.columns.push(0);
                let mut end = 0_i64;
                for column in 0..count {
                    let names = grid.line(column).map(&mut name_width).max().unwrap_or(0);
                    let width = names.saturating_add(Self::beside_name()).clamp(MIN_COLUMN, most);
                    end = end.saturating_add(i64::from(width));
                    grid.columns.push(end);
                }
            }
        }
        grid
    }

    /// Compact: what of a column's width isn't the name's.
    const fn beside_name() -> i32 {
        PAD_X.saturating_mul(2).saturating_add(SMALL_ICON).saturating_add(ICON_GAP)
    }

    pub(crate) fn per_line(&self) -> usize {
        self.per_line.max(1)
    }

    pub(crate) fn lines(&self) -> usize {
        self.len.div_ceil(self.per_line())
    }

    /// The items of a line.
    fn line(&self, line: usize) -> Range<usize> {
        let start = line.saturating_mul(self.per_line()).min(self.len);
        start..start.saturating_add(self.per_line()).min(self.len)
    }

    /// Where a line begins in the content. The one after the last begins where the content ends.
    pub(crate) fn line_start(&self, line: usize) -> i64 {
        let line = line.min(self.lines());
        match self.mode {
            Mode::Compact => self.columns.get(line).copied().unwrap_or(0),
            Mode::Icons(_) => wide(line).saturating_mul(self.cell_height.into()),
        }
    }

    /// The line at this place of the content, or the last.
    pub(crate) fn line_at(&self, position: i64) -> usize {
        let last = self.lines().saturating_sub(1);
        let line = match self.mode {
            Mode::Compact => {
                self.columns.partition_point(|&start| start <= position).saturating_sub(1)
            }
            Mode::Icons(_) => {
                let line = position.checked_div(self.cell_height.into()).unwrap_or(0);
                usize::try_from(line).unwrap_or(0)
            }
        };
        line.min(last)
    }

    /// How long the content is.
    pub(crate) fn length(&self) -> i64 {
        self.line_start(self.lines())
    }

    /// How much of it is in sight.
    pub(crate) fn page(&self) -> i64 {
        let page = match self.mode {
            Mode::Compact => self.sizes.width,
            Mode::Icons(_) => self.sizes.height,
        };
        page.max(0).into()
    }

    /// What one press on a scrollbar's arrow moves.
    pub(crate) fn step(&self) -> i64 {
        match self.mode {
            Mode::Compact => i64::from(self.across).saturating_mul(2),
            Mode::Icons(_) => i64::from(self.cell_height / 2),
        }
    }

    /// Items in as many lines as are in sight.
    pub(crate) fn per_page(&self) -> usize {
        let average = self.length().checked_div(wide(self.lines())).unwrap_or(0).max(1);
        let lines = self.page().checked_div(average).unwrap_or(1).max(1);
        self.per_line().saturating_mul(usize::try_from(lines).unwrap_or(1))
    }

    /// The item at a point of the view.
    pub(crate) fn item_at(&self, x: i32, y: i32, scrolled: i64) -> Option<usize> {
        if x < 0 || y < 0 {
            return None;
        }
        let (along, across) = match self.mode {
            Mode::Compact => (x, y),
            Mode::Icons(_) => (y, x),
        };
        let position = scrolled.saturating_add(along.into());
        if position >= self.length() {
            return None;
        }
        let nth = usize::try_from(across.checked_div(self.across)?).ok()?;
        self.line(self.line_at(position)).nth(nth)
    }

    /// Where an item is in the view.
    pub(crate) fn place(&self, item: usize, scrolled: i64) -> Place {
        let line = item.checked_div(self.per_line()).unwrap_or(0);
        let nth = item.checked_rem(self.per_line()).unwrap_or(0);
        let across = narrow(wide(nth).saturating_mul(self.across.into()));
        let start = self.line_start(line);
        let along = narrow(start.saturating_sub(scrolled));
        match self.mode {
            Mode::Compact => {
                let end = self.line_start(line.saturating_add(1));
                let width = narrow(end.saturating_sub(start));
                Place { x: along, y: across, width, height: self.across }
            }
            Mode::Icons(_) => {
                Place { x: across, y: along, width: self.across, height: self.cell_height }
            }
        }
    }

    /// The items that may show in the part of the view from `start` to `end`, in the direction in
    /// which it scrolls.
    pub(crate) fn in_part(&self, start: i32, end: i32, scrolled: i64) -> Range<usize> {
        let first = self.line_at(scrolled.saturating_add(start.max(0).into()));
        let last = self.line_at(scrolled.saturating_add(end.max(0).into()));
        self.line(first).start..self.line(last).end
    }
}
