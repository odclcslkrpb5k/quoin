//! The folders that lead to the one that is shown, each a button. What has no room is behind "…".

use std::ops::Range;

use logic::Place;
use paranoid_ui::theme::Theme;
use paranoid_ui::{
    Color, Context, DragOver, Key, Measure, Modifiers, MouseButton, Painter, Point, Rect, Response,
    Taking, TextStyle, Verdict, View, ViewEvent,
};

use crate::dragging::{TAKEN, verdict};
use crate::message::{Message, PathDid};

/// For folders that there is no room for.
const MORE: &str = "…";

/// One folder of the bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crumb {
    pub place: Place,
    pub label: String,
}

/// The folders down to `deep`: from `home`, the home folder of its machine, if it is in there, else
/// from the root. The first says which machine it is, if it isn't this one.
pub(crate) fn crumbs(deep: &Place, home: Option<&Place>) -> Vec<Crumb> {
    let home = home.filter(|home| !home.is_root() && deep.is_under(home));
    let mut places = vec![deep.clone()];
    while let Some(last) = places.last()
        && !last.is_root()
        && Some(last) != home
    {
        places.push(last.parent());
    }
    let first = places.len().saturating_sub(1);
    let label = |(at, place): (usize, &Place)| {
        let host = place.host().filter(|_| at == first);
        match host {
            Some(host) if home.is_some() => format!("{}: {}", host.as_str(), place.shown_name()),
            Some(host) => host.as_str().to_owned(),
            None if at == first && home.is_none() => "File System".to_owned(),
            None => place.shown_name(),
        }
    };
    let crumb = |(at, place)| Crumb { label: label((at, place)), place: place.clone() };
    let mut crumbs: Vec<Crumb> = places.iter().enumerate().map(crumb).collect();
    crumbs.reverse();
    crumbs
}

/// Which of the buttons there is room for: `current` always, and then those nearest to it, first the
/// folders that it is in. `more` is the width of a button for the rest, at either end.
fn fold(widths: &[i32], current: usize, room: i32, more: i32) -> Range<usize> {
    let total = widths.iter().fold(0_i32, |sum, &width| sum.saturating_add(width));
    if total <= room {
        return 0..widths.len();
    }
    let width = |range: Range<usize>| {
        let inside = widths.get(range.clone()).unwrap_or_default();
        let start = if range.start > 0 { more } else { 0 };
        let end = if range.end < widths.len() { more } else { 0 };
        inside.iter().fold(start.saturating_add(end), |sum, &width| sum.saturating_add(width))
    };
    let mut shown = current..current.saturating_add(1);
    while let Some(start) = shown.start.checked_sub(1)
        && width(start..shown.end) <= room
    {
        shown.start = start;
    }
    while shown.end < widths.len() && width(shown.start..shown.end.saturating_add(1)) <= room {
        shown.end = shown.end.saturating_add(1);
    }
    shown
}

/// What a button of the bar is.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Part {
    Folder(usize),
    /// Those that there is no room for.
    More(Range<usize>),
}

#[derive(Debug)]
struct Placed {
    part: Part,
    label: String,
    rect: Rect,
}

/// The bar.
#[derive(Debug, Default)]
pub struct PathBar {
    crumbs: Vec<Crumb>,
    /// Which of them is shown in the window.
    current: usize,
    placed: Vec<Placed>,
    /// The button that is held down.
    pressed: Option<usize>,
    /// The one that the keyboard is at.
    cursor: usize,
    /// The one that something is dragged over.
    drop_on: Option<usize>,
}

impl PathBar {
    /// Shows other folders.
    pub(crate) fn show(&mut self, crumbs: Vec<Crumb>, current: &Place) -> Response<Message> {
        self.current = crumbs.iter().position(|crumb| crumb.place == *current).unwrap_or(0);
        self.crumbs = crumbs;
        self.pressed = None;
        self.drop_on = None;
        Response::none().layout()
    }

    /// The buttons' texts, with "[]" around the one of the folder that is shown.
    #[must_use]
    pub fn labels(&self) -> Vec<String> {
        let label = |placed: &Placed| {
            let is_current = placed.part == Part::Folder(self.current);
            if is_current { format!("[{}]", placed.label) } else { placed.label.clone() }
        };
        self.placed.iter().map(label).collect()
    }

    /// Where a button is, by its text.
    #[must_use]
    pub fn place_of(&self, label: &str) -> Option<Rect> {
        self.placed.iter().find(|placed| placed.label == label).map(|placed| placed.rect)
    }

    fn at(&self, at: Point) -> Option<usize> {
        self.placed.iter().position(|placed| placed.rect.contains(at))
    }

    /// Does what a click on a button does.
    fn choose(&self, at: usize) -> Response<Message> {
        let did = self.placed.get(at).and_then(|placed| match &placed.part {
            Part::Folder(folder) => {
                self.crumbs.get(*folder).map(|crumb| PathDid::Go(crumb.place.clone()))
            }
            Part::More(hidden) => {
                let hidden = self.crumbs.get(hidden.clone()).unwrap_or_default();
                Some(PathDid::More(hidden.to_vec(), placed.rect))
            }
        });
        let answer = Response::none().redraw();
        match did {
            Some(did) => answer.message(Message::Path(did)),
            None => answer,
        }
    }

    /// The folder of a button.
    fn folder(&self, at: usize) -> Option<&Place> {
        match self.placed.get(at)?.part {
            Part::Folder(folder) => self.crumbs.get(folder).map(|crumb| &crumb.place),
            Part::More(_) => None,
        }
    }

    fn menu(&self, at: usize) -> Response<Message> {
        let placed = self.placed.get(at);
        let found = placed.and_then(|placed| match placed.part {
            Part::Folder(folder) => self.crumbs.get(folder).map(|crumb| (crumb, placed.rect)),
            Part::More(_) => None,
        });
        match found {
            Some((crumb, rect)) => {
                Response::none().message(Message::Path(PathDid::Menu(crumb.place.clone(), rect)))
            }
            None => Response::none(),
        }
    }

    fn key(&mut self, key: Key, held: Modifiers) -> Response<Message> {
        if held.ctrl || held.alt || held.logo {
            return Response::unused();
        }
        let last = self.placed.len().saturating_sub(1);
        match key {
            Key::Left => self.cursor = self.cursor.saturating_sub(1),
            Key::Right => self.cursor = self.cursor.saturating_add(1).min(last),
            Key::Enter | Key::Char(' ') => return self.choose(self.cursor),
            Key::Menu => return self.menu(self.cursor),
            Key::F(10) if held.shift => return self.menu(self.cursor),
            Key::Tab
            | Key::Escape
            | Key::Backspace
            | Key::Delete
            | Key::Up
            | Key::Down
            | Key::Home
            | Key::End
            | Key::PageUp
            | Key::PageDown
            | Key::F(_)
            | Key::Char(_) => return Response::unused(),
        }
        Response::none().redraw()
    }
}

/// The room around a button's text, on one side.
fn edge(theme: &Theme) -> i32 {
    i32::from(theme.padding).saturating_add(theme.bevel.into())
}

/// Draws a button's edge, as the toolkit draws its own.
fn bevel(painter: &mut Painter<'_>, rect: Rect, width: u8, light: Color, shade: Color) {
    for step in 0..i32::from(width) {
        let rect = rect.inset(step);
        let (right, bottom) = (rect.right().saturating_sub(1), rect.bottom().saturating_sub(1));
        painter.fill(Rect::new(rect.x(), bottom, rect.w(), 1), shade);
        painter.fill(Rect::new(right, rect.y(), 1, rect.h()), shade);
        painter.fill(Rect::new(rect.x(), rect.y(), rect.w(), 1), light);
        painter.fill(Rect::new(rect.x(), rect.y(), 1, rect.h()), light);
    }
}

impl View<Message> for PathBar {
    fn layout(&mut self, cx: &Context<'_>, text: &mut Measure<'_>) -> Response<Message> {
        let around = edge(cx.theme).saturating_mul(2);
        let mut width = |label: &str| text.width(TextStyle::Bold, label).saturating_add(around);
        let more = width(MORE);
        let widths: Vec<i32> = self.crumbs.iter().map(|crumb| width(&crumb.label)).collect();
        let shown = fold(&widths, self.current, cx.size.w(), more);
        let mut parts = Vec::new();
        if shown.start > 0 {
            parts.push(Part::More(0..shown.start));
        }
        parts.extend(shown.clone().map(Part::Folder));
        if shown.end < widths.len() {
            parts.push(Part::More(shown.end..widths.len()));
        }
        let ends = i32::try_from(parts.len().saturating_sub(shown.len())).unwrap_or(0);
        // Only one that is alone can be wider than this.
        let most = cx.size.w().saturating_sub(more.saturating_mul(ends));
        let mut left = 0_i32;
        self.placed.clear();
        for part in parts {
            let (label, wants) = match &part {
                Part::More(_) => (MORE.to_owned(), more),
                Part::Folder(at) => {
                    let label = self.crumbs.get(*at).map_or("", |crumb| &crumb.label);
                    let wants = widths.get(*at).copied().unwrap_or(0).min(most);
                    let room = wants.saturating_sub(around);
                    (text.shorten(TextStyle::Bold, label, room), wants)
                }
            };
            self.placed.push(Placed { part, label, rect: Rect::new(left, 0, wants, cx.size.h()) });
            left = left.saturating_add(wants);
        }
        let current = |placed: &Placed| placed.part == Part::Folder(self.current);
        self.cursor = self.placed.iter().position(current).unwrap_or(0);
        Response::none()
    }

    fn event(&mut self, _cx: &Context<'_>, event: ViewEvent) -> Response<Message> {
        match event {
            ViewEvent::Pressed { at, button: MouseButton::Left, .. } => {
                self.pressed = self.at(at);
                self.cursor = self.pressed.unwrap_or(self.cursor);
                Response::none().redraw()
            }
            ViewEvent::Pressed { at, button: MouseButton::Right, .. } => {
                self.at(at).map_or_else(Response::none, |at| self.menu(at))
            }
            ViewEvent::Released { at, button: MouseButton::Left } => {
                let pressed = self.pressed.take();
                match pressed.filter(|_| self.at(at) == pressed) {
                    Some(button) => self.choose(button),
                    None => Response::none().redraw(),
                }
            }
            ViewEvent::Cancelled => {
                self.pressed = None;
                Response::none().redraw()
            }
            ViewEvent::Key(key, held) => self.key(key, held),
            ViewEvent::Focus(_) => Response::none().redraw(),
            ViewEvent::Pressed { .. }
            | ViewEvent::Released { .. }
            | ViewEvent::Moved { .. }
            | ViewEvent::Wheel { .. }
            | ViewEvent::ScrollTo(_)
            | ViewEvent::Timer(_)
            | _ => Response::none(),
        }
    }

    fn drag_over(
        &mut self,
        _cx: &Context<'_>,
        over: Option<&DragOver>,
    ) -> (Verdict, Response<Message>) {
        let over = over.filter(|over| verdict(over) != Verdict::No);
        self.drop_on = over.and_then(|over| self.at(over.at));
        self.drop_on = self.drop_on.filter(|&at| self.folder(at).is_some());
        let said = over.filter(|_| self.drop_on.is_some()).map_or(Verdict::No, verdict);
        (said, Response::none().redraw())
    }

    fn dropped(&mut self, _cx: &Context<'_>, over: &DragOver) -> Taking<Message> {
        match self.at(over.at).and_then(|at| self.folder(at)).cloned() {
            Some(into) => Taking::read(&TAKEN, move |got| Message::Dropped(into, got)),
            None => Taking::none(),
        }
    }

    fn paint(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        let theme = cx.theme;
        painter.fill(Rect::of(cx.size), theme.face);
        for (at, placed) in self.placed.iter().enumerate() {
            let is_held = self.pressed == Some(at)
                && cx.pointer.is_some_and(|pointer| placed.rect.contains(pointer));
            let is_current = placed.part == Part::Folder(self.current);
            let (fill, ink) = if self.drop_on == Some(at) {
                (theme.drop_target, theme.text_on_drop_target)
            } else if is_held {
                (theme.active, theme.text_on_active)
            } else if is_current {
                (theme.field, theme.text_on_field)
            } else {
                (theme.face, theme.text)
            };
            painter.fill(placed.rect, fill);
            let (light, shade) = if is_held || is_current {
                (theme.shade, theme.light)
            } else {
                (theme.light, theme.shade)
            };
            bevel(painter, placed.rect, theme.bevel, light, shade);
            let height = painter.measure().line_height(TextStyle::Bold);
            let x = placed.rect.x().saturating_add(edge(theme));
            let start = Point::new(x, placed.rect.middle(height));
            painter.text(start, TextStyle::Bold, &placed.label, ink);
            if cx.focus_visible && at == self.cursor {
                painter.dotted(placed.rect.inset(i32::from(theme.bevel).saturating_add(1)), ink);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use logic::Host;

    use super::*;

    fn labels(deep: &Place, home: Option<&Place>) -> String {
        let labels: Vec<_> = crumbs(deep, home).into_iter().map(|crumb| crumb.label).collect();
        labels.join("|")
    }

    #[test]
    fn it_starts_at_home_or_at_the_root() {
        let place = |path: &str| Place::here(Path::new(path)).expect("a place");
        let home = place("/home/me");
        assert_eq!(labels(&place("/home/me/a/b"), Some(&home)), "me|a|b");
        assert_eq!(labels(&home, Some(&home)), "me");
        assert_eq!(labels(&place("/usr/lib"), Some(&home)), "File System|usr|lib");
        assert_eq!(labels(&place("/home/me"), Some(&place("/"))), "File System|home|me");
        let host = Host::new("ws").expect("a host");
        let there = |path: &str| Place::there(&host, Path::new(path)).expect("a place");
        assert_eq!(labels(&there("/home/me/a"), Some(&there("/home/me"))), "ws: me|a");
        assert_eq!(labels(&there("/home/me/a"), None), "ws|home|me|a");
        // Another machine's home is somewhere else.
        assert_eq!(labels(&there("/home/me/a"), Some(&home)), "ws|home|me|a");
    }

    #[test]
    fn it_keeps_what_is_nearest_to_the_current_folder() {
        let widths = [50, 50, 50, 50, 50];
        assert_eq!(fold(&widths, 0, 250, 10), 0..5);
        assert_eq!(fold(&widths, 4, 249, 10), 1..5);
        assert_eq!(fold(&widths, 4, 160, 10), 2..5);
        assert_eq!(fold(&widths, 4, 159, 10), 3..5);
        assert_eq!(fold(&widths, 0, 170, 10), 0..3);
        assert_eq!(fold(&widths, 2, 120, 10), 1..3);
        // It is there even if it hasn't the room, and nothing else.
        assert_eq!(fold(&widths, 3, 20, 10), 3..4);
        assert_eq!(fold(&[], 0, 20, 10), 0..0);
    }
}
