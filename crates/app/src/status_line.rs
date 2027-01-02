//! The line below the files: what is there or selected, git's summary, and what goes on with files of other
//! machines. What there is no room for is shortened. A click shows all of it, on as many lines as it takes, and
//! the next one goes back.

use std::time::Duration;

use paranoid_ui::theme::Theme;
use paranoid_ui::{
    Context, Measure, MouseButton, Painter, Point, Pointer, Rect, Response, TextStyle, View,
    ViewEvent,
};

use crate::message::Message;
use crate::shortcuts::Command;

const STYLE: TextStyle = TextStyle::Regular;
/// Between the edge and the text, to the left and right.
const PAD_X: i32 = 4;
/// Above and below the lines when all is shown: as much as a compact button beside them has, so that one line
/// needs no more room open than closed.
const PAD_Y: i32 = 1;
/// Between two parts on one line: about two letters, so that they don't read as one.
const GAP: i32 = 18;
/// The most lines that one part gets when all is shown: a path of 4096 bytes would fill the window.
const LINES_MAX: usize = 6;
/// How long something stays that needs no answer: long enough to be read after a look at another window.
const PASSING: Duration = Duration::from_secs(10);
/// The timer for that.
const PASSED: u32 = 0;
/// The timer that has the height follow the width.
const WIDTH_CHANGED: u32 = 1;

/// What each part says. An empty one takes no room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Folder,
    Git,
    Activity,
}

const PARTS: [Part; 3] = [Part::Folder, Part::Git, Part::Activity];

#[derive(Debug)]
struct Placed {
    part: Part,
    text: String,
    rect: Rect,
    is_cut: bool,
}

/// The line.
#[derive(Debug, Default)]
pub struct StatusLine {
    folder: String,
    git: String,
    /// What there is to say of git's summary besides.
    about_git: String,
    activity: String,
    shows_all: bool,
    /// As it was laid out last.
    width: i32,
    placed: Vec<Placed>,
}

/// Shares `room` among parts that want so much: who wants less than an equal share gets it all, and the others
/// share the rest. So none is squeezed out by a longer one.
fn share(wants: [i32; 3], room: i32) -> [i32; 3] {
    let mut order = [0, 1, 2].map(|at: usize| (wants.get(at).copied().unwrap_or(0), at));
    order.sort_unstable();
    let (mut left, mut gets) = (room.max(0), [0; 3]);
    for ((want, at), sharers) in order.into_iter().zip([3, 2, 1]) {
        let got = want.min(left.checked_div(sharers).unwrap_or(0));
        left = left.saturating_sub(got);
        if let Some(part) = gets.get_mut(at) {
            *part = got;
        }
    }
    gets
}

impl StatusLine {
    fn text(&self, part: Part) -> &str {
        match part {
            Part::Folder => &self.folder,
            Part::Git => &self.git,
            Part::Activity => &self.activity,
        }
    }

    /// Says something else of the folder that is shown.
    pub(crate) fn show_folder(&mut self, text: String) -> Response<Message> {
        self.folder = text;
        Response::none().layout()
    }

    /// Nothing is to be said.
    pub(crate) fn is_empty(&self) -> bool {
        self.folder.is_empty() && self.git.is_empty() && self.activity.is_empty()
    }

    /// Git's summary, empty if there is none, and what there is to say about it.
    pub fn show_git(&mut self, summary: String, about: String) -> Response<Message> {
        self.git = summary;
        self.about_git = about;
        Response::none().layout()
    }

    /// What goes on with files that are open. If it is `passing`, a message says when it has been there for long
    /// enough.
    pub(crate) fn show_activity(&mut self, text: String, passing: bool) -> Response<Message> {
        self.activity = text;
        let answer = Response::none().layout();
        if passing { answer.timer(PASSED, PASSING) } else { answer.stop_timer(PASSED) }
    }

    /// What can be read, a line for each: for tests.
    #[must_use]
    pub fn lines(&self) -> Vec<&str> {
        self.placed.iter().map(|placed| placed.text.as_str()).collect()
    }

    /// All lines, one below the other.
    fn all_lines(&self, text: &mut Measure<'_>, width: i32) -> Vec<Placed> {
        let (high, room) = (text.line_height(STYLE), inside(width));
        let mut placed = Vec::new();
        let mut top = PAD_Y;
        for part in PARTS.into_iter().filter(|&part| !self.text(part).is_empty()) {
            for line in text.wrap(STYLE, self.text(part), room, LINES_MAX) {
                let rect = Rect::new(PAD_X, top, room, high);
                placed.push(Placed { part, text: line, rect, is_cut: false });
                top = top.saturating_add(high);
            }
        }
        placed
    }

    /// One line: the folder at the left, and the others at the right.
    fn one_line(&self, text: &mut Measure<'_>, width: i32, height: i32) -> Vec<Placed> {
        let shown = PARTS.iter().filter(|&&part| !self.text(part).is_empty()).count();
        let others = shown.saturating_sub(1);
        let gaps = GAP.saturating_mul(i32::try_from(others).unwrap_or(0));
        let wants = PARTS.map(|part| text.width(STYLE, self.text(part)));
        let gets = share(wants, inside(width).saturating_sub(gaps));
        let high = text.line_height(STYLE);
        let top = Rect::new(0, 0, width, height).middle(high);
        let mut placed = Vec::new();
        let mut right = width.saturating_sub(PAD_X);
        for ((part, wants), gets) in PARTS.into_iter().zip(wants).zip(gets).rev() {
            if self.text(part).is_empty() {
                continue;
            }
            let is_cut = gets < wants;
            let whole = self.text(part);
            let line = match (is_cut, part) {
                (false, _) => whole.to_owned(),
                // What comes first says the most.
                (true, Part::Folder | Part::Git) => text.cut(STYLE, whole, gets),
                // It may be about a long name, between what happened and where.
                (true, Part::Activity) => text.shorten(STYLE, whole, gets),
            };
            let left = if part == Part::Folder { PAD_X } else { right.saturating_sub(gets) };
            placed.push(Placed {
                part,
                text: line,
                rect: Rect::new(left, top, gets, high),
                is_cut,
            });
            right = left.saturating_sub(GAP);
        }
        placed.reverse();
        placed
    }
}

/// The room for text.
fn inside(width: i32) -> i32 {
    width.saturating_sub(PAD_X.saturating_mul(2)).max(0)
}

impl View<Message> for StatusLine {
    fn layout(&mut self, cx: &Context<'_>, text: &mut Measure<'_>) -> Response<Message> {
        let is_other = self.width != cx.size.w();
        self.width = cx.size.w();
        self.placed = if self.shows_all {
            let mut placed = self.all_lines(text, self.width);
            // In the middle, where the one line is that this may have been.
            let high = placed.last().map_or(0, |last| last.rect.bottom()).saturating_add(PAD_Y);
            let down = Rect::new(0, 0, 0, cx.size.h()).middle(high).max(0);
            for line in &mut placed {
                line.rect = line.rect.moved(0, down);
            }
            placed
        } else {
            self.one_line(text, self.width, cx.size.h())
        };
        // The height was asked for before the new width was known.
        if is_other && self.shows_all {
            Response::none().timer(WIDTH_CHANGED, Duration::ZERO)
        } else {
            Response::none()
        }
    }

    fn height(&self, theme: &Theme, text: &mut Measure<'_>) -> i32 {
        if !self.shows_all {
            return text.line_height(STYLE);
        }
        let bottom = self.all_lines(text, self.width).last().map_or(0, |last| last.rect.bottom());
        // The view has an edge of its own.
        bottom.saturating_add(PAD_Y).saturating_add(i32::from(theme.bevel).saturating_mul(2))
    }

    fn event(&mut self, _cx: &Context<'_>, event: ViewEvent) -> Response<Message> {
        match event {
            ViewEvent::Pressed { button: MouseButton::Left, .. } => {
                self.shows_all = !self.shows_all;
                Response::none().layout()
            }
            ViewEvent::Pressed { button: MouseButton::Right, .. } => {
                Response::none().message(Message::Do(Command::FolderMenu))
            }
            ViewEvent::Timer(PASSED) => {
                Response::none().message(Message::Passed(self.activity.clone()))
            }
            ViewEvent::Timer(WIDTH_CHANGED) => Response::none().layout(),
            ViewEvent::Key(..) => Response::unused(),
            ViewEvent::Pressed { .. }
            | ViewEvent::Released { .. }
            | ViewEvent::Moved { .. }
            | ViewEvent::Hover(_)
            | ViewEvent::Cancelled
            | ViewEvent::Wheel { .. }
            | ViewEvent::ScrollTo(_)
            | ViewEvent::Focus(_)
            | ViewEvent::Timer(_)
            | _ => Response::none(),
        }
    }

    /// A click does something.
    fn pointer(&self, _at: Point) -> Pointer {
        Pointer::Link
    }

    /// All of what is cut, and what else there is to say.
    fn tip(&self, at: Point) -> Option<(Rect, String)> {
        let placed = self.placed.iter().find(|placed| placed.rect.contains(at))?;
        let text = match (placed.part, placed.is_cut) {
            (Part::Git, true) => format!("{}. {}", self.git, self.about_git),
            (Part::Git, false) => self.about_git.clone(),
            (part, true) => self.text(part).to_owned(),
            (_, false) => return None,
        };
        Some((placed.rect, text))
    }

    fn paint(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        for placed in &self.placed {
            let at = Point::new(placed.rect.x(), placed.rect.y());
            painter.text(at, STYLE, &placed.text, cx.theme.text_on_view);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_part_is_squeezed_out() {
        assert_eq!(share([100, 50, 0], 200), [100, 50, 0], "there is room for all");
        assert_eq!(share([300, 300, 300], 300), [100, 100, 100]);
        assert_eq!(share([250, 600, 20], 300), [140, 140, 20], "who wants little gets it");
        assert_eq!(share([10, 10, 10], 0), [0; 3]);
        assert_eq!(share([10, 10, 10], -5), [0; 3]);
    }
}
