//! A tab on its way to another window of Quoin, which may be another process: what it takes along, as
//! text. What is read here may come from any program.

use crate::clipboard::{line_place, place_line};
use crate::place::Place;

/// How many places a tab remembers, each way.
pub const HISTORY_MAX: usize = 100;
/// The longest that is read, in bytes: the place, the deepest one, a document's file and all of the
/// history, each path of Linux's longest, 4096 bytes, escaped to three times that.
const MOVED_TAB_MAX: usize = (3 + 2 * HISTORY_MAX) * 3 * 4096;
/// The length of the toolkit's ticket for a view that moves: letters and digits.
const TICKET_LEN: usize = 64;
/// The longest id of an application: it is the name of a file, and Linux has none longer.
const ID_MAX: usize = 255;

/// A file that an application shows in the tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovedDocument {
    pub file: Place,
    /// The application's id. Only that: as this may come from any program, whoever reads it looks up
    /// among the installed ones what there is to start.
    pub application: String,
    /// With it the application goes on in the other window, with all that is unsaved.
    pub ticket: String,
}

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
    pub document: Option<MovedDocument>,
}

/// The number in the first line, then in each line what a place is, a space and the place. Of a document
/// the application and the ticket are in a line behind that of its file.
#[must_use]
pub fn format_moved_tab(tab: &MovedTab) -> String {
    let one = |what: &'static str, place: &Place| format!("\n{what} {}", place_line(place));
    let mut out = format!("{:016x}", tab.mark);
    out.push_str(&one("at", &tab.place));
    out.push_str(&one("deep", &tab.deep));
    if let Some(MovedDocument { file, application, ticket }) = &tab.document {
        out.push_str(&one("file", file));
        out.extend(["\nby ", application.as_str(), " ", ticket.as_str()]);
    }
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
    let mut lines = str::from_utf8(data).ok()?.split('\n').peekable();
    let mark = lines.next().filter(|mark| mark.len() == 16)?;
    let mark = u64::from_str_radix(mark, 16).ok()?;
    let mut next = |what: &str| {
        let (its, place) = lines.next()?.split_once(' ')?;
        (its == what).then(|| line_place(place.as_bytes()))?
    };
    let (place, deep) = (next("at")?, next("deep")?);
    let document = match lines.next_if(|line| line.starts_with("file ")) {
        Some(file) => Some(parse_document(file, lines.next()?)?),
        None => None,
    };
    let (back, forward) = (Vec::new(), Vec::new());
    let mut tab = MovedTab { mark, place, deep, back, forward, document };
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

fn parse_document(file: &str, by: &str) -> Option<MovedDocument> {
    let file = line_place(file.strip_prefix("file ")?.as_bytes())?;
    let (application, ticket) = by.strip_prefix("by ")?.split_once(' ')?;
    let is_id = (1..=ID_MAX).contains(&application.len())
        && application.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte));
    let is_ticket =
        ticket.len() == TICKET_LEN && ticket.bytes().all(|byte| byte.is_ascii_alphanumeric());
    // Files of other machines aren't shown in tabs.
    (is_id && is_ticket && file.as_local().is_some()).then(|| MovedDocument {
        file,
        application: application.to_owned(),
        ticket: ticket.to_owned(),
    })
}
