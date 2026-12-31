//! A tab on its way to another window of Quoin, which may be another process: what it takes along, as
//! text. What is read here may come from any program.

use crate::clipboard::{line_place, place_line};
use crate::place::Place;

/// How many places a tab remembers, each way.
pub const HISTORY_MAX: usize = 100;
/// The longest that is read, in bytes: the place, the deepest one and all of the history, each path of
/// Linux's longest, 4096 bytes, escaped to three times that.
const MOVED_TAB_MAX: usize = (2 + 2 * HISTORY_MAX) * 3 * 4096;

/// Where a tab is, and where it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovedTab {
    /// By this number the window that it comes from knows it again.
    pub mark: u64,
    pub place: Place,
    /// The deepest folder that the path goes on to.
    pub deep: Place,
    /// Where back leads. The most recent is last, here and in `forward`.
    pub back: Vec<Place>,
    pub forward: Vec<Place>,
}

/// The number in the first line, then in each line what a place is, a space and the place.
#[must_use]
pub fn format_moved_tab(tab: &MovedTab) -> String {
    let one = |what: &'static str, place: &Place| format!("\n{what} {}", place_line(place));
    let mut out = format!("{:016x}", tab.mark);
    out.push_str(&one("at", &tab.place));
    out.push_str(&one("deep", &tab.deep));
    out.extend(tab.back.iter().map(|place| one("back", place)));
    out.extend(tab.forward.iter().map(|place| one("forward", place)));
    out
}

/// What `format_moved_tab` wrote. None if anything about it isn't right: half a tab helps nobody.
#[must_use]
pub fn parse_moved_tab(data: &[u8]) -> Option<MovedTab> {
    if data.len() > MOVED_TAB_MAX {
        return None;
    }
    let mut lines = str::from_utf8(data).ok()?.split('\n');
    let mark = lines.next().filter(|mark| mark.len() == 16)?;
    let mark = u64::from_str_radix(mark, 16).ok()?;
    let mut next = |what: &str| {
        let (its, place) = lines.next()?.split_once(' ')?;
        (its == what).then(|| line_place(place.as_bytes()))?
    };
    let (place, deep) = (next("at")?, next("deep")?);
    let mut tab = MovedTab { mark, place, deep, back: Vec::new(), forward: Vec::new() };
    for line in lines {
        let (what, place) = line.split_once(' ')?;
        let places = match what {
            "back" => &mut tab.back,
            "forward" => &mut tab.forward,
            _ => return None,
        };
        if places.len() >= HISTORY_MAX {
            return None;
        }
        places.push(line_place(place.as_bytes())?);
    }
    tab.deep.is_under(&tab.place).then_some(tab)
}
