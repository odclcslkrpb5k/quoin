//! The file view as the toolkit has views: events go to `view::FileView`, and what that says is
//! drawn.

use std::borrow::Cow;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use base::EntryKind;
use logic::Place;
use paranoid_ui as ui;
use paranoid_ui::{
    Axis, Color, Context, DragOver, Measure, Modifiers, MouseButton, Painter, Point, Rect,
    Response, Taking, TextStyle, Verdict, ViewEvent,
};
use view::{
    Changed, Did, DropOn, FileView, Folder, Held, Item, Key, Mode, Place as Part, Row, Sizes,
    State, Style,
};

use crate::dragging::{Dragged, FETCH_MAX, TAKEN, drag, verdict};
use crate::icons::Icons;
use crate::look::git_color;
use crate::message::{Happened, Message, News};
use crate::shortcuts::shortcut;

/// Between a cell's side and what is in it.
const PAD_X: i32 = 4;
/// Above the icon, in Icons.
const PAD_TOP: i32 = 4;
/// Between an icon and its name.
const ICON_GAP: i32 = 4;
/// How far git's colour goes past the name, on each side.
const GIT_PAD: i32 = 2;
/// The lines a name may take below its icon.
const LABEL_LINES: usize = 2;
/// A wheel's step, in the parts that the toolkit counts.
const WHEEL_STEP: i64 = 120;
/// How much of an icon's side the mark of a file that is being edited takes, and its least size.
const BADGE_PART: i32 = 3;
const BADGE_MIN: i32 = 9;
/// The timer that ends a search.
const SEARCH: u32 = 1;
/// The timer that scrolls while something is held near an edge.
const EDGE: u32 = 2;
const EDGE_EVERY: Duration = Duration::from_millis(40);

/// Tells the time since some moment.
#[derive(Clone)]
pub struct Clock(Rc<dyn Fn() -> Duration>);

impl Clock {
    pub fn new(now: impl Fn() -> Duration + 'static) -> Self {
        Self(Rc::new(now))
    }

    pub(crate) fn now(&self) -> Duration {
        (self.0)()
    }
}

impl fmt::Debug for Clock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Clock").field(&self.now()).finish()
    }
}

/// A folder's files in a window.
#[derive(Debug)]
pub struct Files {
    view: FileView,
    icons: Arc<Icons>,
    clock: Clock,
    /// What the wheel turned and didn't scroll yet, as it was less than a pixel.
    turned: i64,
    /// The folder that it shows.
    place: Place,
    /// Where the left button went down, until that is a drag or over.
    pressed_at: Option<Point>,
    /// What is dragged now came from here.
    is_dragged: bool,
    /// Where something is dragged over it, and what that would be dropped on.
    over: Option<Point>,
    drop_on: Option<DropOn>,
}

fn text_style(style: Style) -> TextStyle {
    match style {
        Style::Plain => TextStyle::Regular,
        Style::Bold => TextStyle::Bold,
        Style::Italic => TextStyle::Italic,
        Style::BoldItalic => TextStyle::BoldItalic,
    }
}

fn rect(place: Part) -> Rect {
    Rect::new(place.x, place.y, place.width, place.height)
}

fn held(keys: Modifiers) -> Held {
    Held { ctrl: keys.ctrl, shift: keys.shift }
}

/// A key as the view knows it; none for those that aren't for it.
fn key(key: ui::Key, keys: Modifiers) -> Option<Key> {
    if shortcut(key, keys).is_some() || keys.alt || keys.logo {
        return None;
    }
    Some(match key {
        ui::Key::Up => Key::Up,
        ui::Key::Down => Key::Down,
        ui::Key::Left => Key::Left,
        ui::Key::Right => Key::Right,
        ui::Key::PageUp => Key::PageUp,
        ui::Key::PageDown => Key::PageDown,
        ui::Key::Home => Key::Home,
        ui::Key::End => Key::End,
        ui::Key::Enter => Key::Enter,
        ui::Key::Menu => Key::Menu,
        ui::Key::F(10) if keys.shift => Key::Menu,
        ui::Key::Escape => Key::Escape,
        ui::Key::Backspace => Key::Backspace,
        ui::Key::Char(letter) => Key::Letter(letter),
        ui::Key::Tab | ui::Key::Delete | ui::Key::F(_) => return None,
    })
}

impl Files {
    #[must_use]
    pub fn new(place: Place, folder: Folder, icons: Arc<Icons>, clock: Clock) -> Self {
        let view = FileView::new(folder, Mode::Compact);
        let (pressed_at, over, drop_on) = (None, None, None);
        Self { view, place, icons, clock, turned: 0, pressed_at, is_dragged: false, over, drop_on }
    }

    /// It is about to show another folder.
    pub(crate) fn go(&mut self, place: Place) {
        self.place = place;
        self.is_dragged = false;
    }

    /// What was dragged out of it has arrived, or not.
    pub(crate) fn drag_ended(&mut self) -> Response<Message> {
        self.is_dragged = false;
        Response::none()
    }

    /// The pointer moved with the button down: past a small distance, what is selected goes with it.
    fn moved(&mut self, cx: &Context<'_>, at: Point) -> Response<Message> {
        let is_far = |from: Point| {
            let (across, down) = (from.x.abs_diff(at.x), from.y.abs_diff(at.y));
            across.max(down) > cx.drag_threshold.unsigned_abs()
        };
        if !self.pressed_at.is_some_and(is_far) {
            return Response::none();
        }
        self.pressed_at = None;
        let Some(held) = self.view.drag() else { return Response::none() };
        let folder = self.view.folder();
        let icon = folder.get(held).and_then(|row| self.icons.get(row.type_id, self.side()));
        let selected = self.view.selected();
        let rows = || selected.iter().filter_map(|&handle| folder.get(handle));
        let is_file = |row: &Row| row.kind == EntryKind::File && !row.is_unreadable;
        let size = rows().fold(0_u64, |sum, row| sum.saturating_add(row.size));
        let dragged = Dragged {
            places: rows().filter_map(|row| self.place.child(row.name()).ok()).collect(),
            can_be_fetched: rows().all(is_file) && size <= FETCH_MAX,
        };
        self.is_dragged = true;
        Response::none().redraw().drag(drag(dragged, icon.map(|icon| (*icon).clone())))
    }

    /// Where something goes that is dropped now.
    fn target(&self) -> Option<Place> {
        match self.drop_on? {
            DropOn::Here => Some(self.place.clone()),
            DropOn::Folder(handle) => self.place.child(self.view.folder().get(handle)?.name()).ok(),
        }
    }

    #[must_use]
    pub fn view(&self) -> &FileView {
        &self.view
    }

    /// The side of its icons.
    #[must_use]
    pub fn side(&self) -> u16 {
        u16::try_from(self.view.mode().icon()).unwrap_or(u16::MAX)
    }

    /// Changes what is shown, and has it drawn.
    pub fn change(&mut self, change: impl FnOnce(&mut FileView, Duration)) -> Response<Message> {
        change(&mut self.view, self.clock.now());
        self.answer()
    }

    /// Takes in news of the folder.
    pub(crate) fn hear(&mut self, news: News) -> (Changed, Response<Message>) {
        let now = self.clock.now();
        let changed = match news {
            News::Rows(update) => self.view.update([update], now),
            News::Git(git) => {
                self.view.set_git(git);
                Changed::default()
            }
            News::Lost(ended) => self.view.disconnect(ended.error.text, ended.needs_login, now),
        };
        (changed, self.answer())
    }

    /// Something may look different.
    fn answer(&self) -> Response<Message> {
        if self.view.is_stale() {
            return Response::none().layout();
        }
        self.want_icons();
        Response::none().redraw()
    }

    /// Has the icons found that are in sight.
    fn want_icons(&self) {
        let side = self.side();
        let whole = Part { x: 0, y: 0, width: i32::MAX, height: i32::MAX };
        let page = i32::try_from(self.view.scroll().page).unwrap_or(i32::MAX);
        let sight = match self.view.mode() {
            Mode::Compact => Part { width: page, ..whole },
            Mode::Icons(_) => Part { height: page, ..whole },
        };
        self.icons.want(self.view.items(sight).map(|item| item.row.type_id), side);
    }

    /// What follows from what a key or a click did.
    fn follow(&self, did: Did, by_key: bool) -> Response<Message> {
        let answer = match self.view.search_until() {
            Some(end) => self.answer().timer(SEARCH, end.saturating_sub(self.clock.now())),
            None => self.answer().stop_timer(SEARCH),
        };
        let answer = answer.message(Message::Files(Happened::Changed));
        match did {
            Did::Unused => Response::unused(),
            Did::Done => answer,
            Did::Missed => answer.bell(),
            Did::Open => answer.message(Message::Files(Happened::Open)),
            Did::Menu => {
                let by = by_key.then(|| self.cursor_place());
                answer.message(Message::Files(Happened::Menu(by)))
            }
        }
    }

    /// Where the cursor is, if it is selected: a menu by it is about it.
    fn cursor_place(&self) -> Rect {
        let whole = Part { x: 0, y: 0, width: i32::MAX, height: i32::MAX };
        let found = self.view.items(whole).find(|item| item.is_cursor && item.is_selected);
        found.map_or(Rect::new(0, 0, 1, 1), |item| rect(item.place))
    }

    /// How far one step of the wheel goes: as in GTK, more in a large window and less for each of
    /// its pixels, which is the page to the power of two thirds.
    fn wheel_step(&self) -> i64 {
        let page = self.view.scroll().page.max(1);
        let square = page.saturating_mul(page);
        (1..=page).take_while(|step| step.saturating_pow(3) <= square).last().unwrap_or(1)
    }

    fn wheel(&mut self, amount: i32) -> Response<Message> {
        let turned = i64::from(amount).saturating_mul(self.wheel_step());
        self.turned = self.turned.saturating_add(turned);
        let pixels = self.turned / WHEEL_STEP;
        self.turned %= WHEEL_STEP;
        if pixels == 0 {
            return Response::none();
        }
        self.view.scroll_by(pixels);
        self.answer()
    }

    fn paint_item(&self, cx: &Context<'_>, painter: &mut Painter<'_>, item: &Item<'_>) {
        let place = rect(item.place);
        let is_compact = self.view.mode() == Mode::Compact;
        let side = self.view.mode().icon();
        let mut ink = cx.theme.text_on_view;
        if item.is_selected {
            let behind = if cx.focused { cx.theme.selected } else { cx.theme.selected_inactive };
            painter.fill(if is_compact { place } else { place.inset(1) }, behind);
            ink = cx.theme.text_on_selected;
        }
        if self.drop_on == Some(DropOn::Folder(item.handle)) {
            painter.fill(place, cx.theme.drop_target);
            ink = cx.theme.text_on_drop_target;
        }
        let icon_at = if is_compact {
            Point::new(place.x().saturating_add(PAD_X), place.middle(side))
        } else {
            Point::new(place.center(side), place.y().saturating_add(PAD_TOP))
        };
        let app =
            if is_compact { None } else { self.icons.app(&self.place, item.row, self.side()) };
        let app = app.unwrap_or_default();
        if let Some(icon) = app.icon.or_else(|| self.icons.get(item.row.type_id, self.side())) {
            painter.image(icon_at, &icon);
        }
        if item.is_edited {
            paint_badge(painter, icon_at, side, cx.theme);
        }
        let style = text_style(item.style);
        let shown = app.text.as_deref().map_or_else(|| item.row.shown(), Cow::from);
        let height = painter.measure().line_height(TextStyle::Regular);
        let look = |room, is_centred| Look { room, is_centred, ink, is_dark: cx.theme.is_dark() };
        if is_compact {
            let before = PAD_X.saturating_add(side).saturating_add(ICON_GAP);
            let width = place.w().saturating_sub(before).saturating_sub(PAD_X);
            let left = place.x().saturating_add(before);
            let room = Rect::new(left, place.middle(height), width, height);
            let line = painter.measure().shorten(style, &shown, width);
            paint_name(painter, item, &[line], look(room, false));
        } else {
            let top = icon_at.y.saturating_add(side).saturating_add(ICON_GAP);
            let width = place.w().saturating_sub(PAD_X.saturating_mul(2));
            let room = Rect::new(place.x().saturating_add(PAD_X), top, width, height);
            let lines = painter.measure().wrap(style, &shown, width, LABEL_LINES);
            paint_name(painter, item, &lines, look(room, true));
        }
        if item.is_cursor && cx.focus_visible {
            painter.dotted(place, ink);
        }
    }
}

/// Draws a pencil on a little plate over the lower right corner of an icon: that file is being edited.
fn paint_badge(painter: &mut Painter<'_>, icon_at: Point, side: i32, theme: &ui::theme::Theme) {
    let badge = side.checked_div(BADGE_PART).unwrap_or(0).max(BADGE_MIN);
    let corner = side.saturating_sub(badge);
    let (x, y) = (icon_at.x.saturating_add(corner), icon_at.y.saturating_add(corner));
    let plate = Rect::new(x, y, badge, badge);
    painter.fill(plate, theme.text_on_view);
    painter.fill(plate.inset(1), theme.view);
    // From the lower left up to the right, two pixels thick.
    for step in 2..badge.saturating_sub(3) {
        let left = x.saturating_add(step);
        let top = plate.bottom().saturating_sub(step).saturating_sub(2);
        painter.fill(Rect::new(left, top, 2, 1), theme.text_on_view);
    }
}

/// How a name is drawn.
#[derive(Clone, Copy)]
struct Look {
    /// Its first line.
    room: Rect,
    is_centred: bool,
    ink: Color,
    is_dark: bool,
}

/// Draws a name, on git's colour for it.
fn paint_name(painter: &mut Painter<'_>, item: &Item<'_>, lines: &[String], look: Look) {
    let style = text_style(item.style);
    let height = painter.measure().line_height(TextStyle::Regular);
    let widths: Vec<i32> = lines.iter().map(|line| painter.measure().width(style, line)).collect();
    let left = |width: i32| if look.is_centred { look.room.center(width) } else { look.room.x() };
    let mut top = look.room.y();
    let all = widths.iter().copied().max().unwrap_or(0);
    let color = if item.is_selected { None } else { git_color(item.git, look.is_dark) };
    if let Some(color) = color.filter(|_| all > 0) {
        let count = i32::try_from(lines.len()).unwrap_or(1);
        let box_width = all.saturating_add(GIT_PAD.saturating_mul(2));
        let box_left = left(all).saturating_sub(GIT_PAD);
        painter.fill(Rect::new(box_left, top, box_width, height.saturating_mul(count)), color);
    }
    for (line, &width) in lines.iter().zip(&widths) {
        painter.text(Point::new(left(width), top), style, line, look.ink);
        top = top.saturating_add(height);
    }
}

impl ui::View<Message> for Files {
    fn layout(&mut self, cx: &Context<'_>, text: &mut Measure<'_>) -> Response<Message> {
        let sizes = Sizes {
            width: cx.size.w(),
            height: cx.size.h(),
            text_height: text.line_height(TextStyle::Regular),
        };
        let fonts = text.generation();
        self.view.layout(sizes, fonts, |style, name| text.width(text_style(style), name));
        self.want_icons();
        Response::none()
    }

    fn scroll(&self) -> ui::Scroll {
        let scroll = self.view.scroll();
        ui::Scroll {
            axis: if scroll.is_sideways { Axis::Horizontal } else { Axis::Vertical },
            length: scroll.length,
            page: scroll.page,
            position: scroll.position,
            step: scroll.step,
        }
    }

    fn event(&mut self, cx: &Context<'_>, event: ViewEvent) -> Response<Message> {
        match event {
            ViewEvent::Pressed { at, button: MouseButton::Left, held: keys, count } => {
                self.pressed_at = Some(at);
                let did = self.view.press(at.x, at.y, held(keys), count);
                self.follow(did, false)
            }
            ViewEvent::Pressed { at, button: MouseButton::Right, .. } => {
                let did = self.view.press_menu(at.x, at.y);
                self.follow(did, false)
            }
            ViewEvent::Released { button: MouseButton::Left, .. } => {
                self.pressed_at = None;
                self.view.release();
                self.follow(Did::Done, false)
            }
            ViewEvent::Cancelled => {
                self.pressed_at = None;
                self.view.cancel_press();
                Response::none()
            }
            ViewEvent::Moved { at, down } if down.left => self.moved(cx, at),
            ViewEvent::Wheel { amount, .. } => self.wheel(amount),
            ViewEvent::ScrollTo(position) => {
                self.view.scroll_to(position);
                self.answer()
            }
            // Held on, it would open whatever comes first in each folder that it gets to.
            ViewEvent::Key(ui::Key::Enter, _) if cx.is_repeat => Response::none(),
            ViewEvent::Key(pressed, keys) => {
                let Some(known) = key(pressed, keys) else { return Response::unused() };
                let did = self.view.key(known, held(keys), self.clock.now());
                self.follow(did, true)
            }
            ViewEvent::Focus(is_here) => {
                let answer = Response::none().redraw();
                if is_here { answer.message(Message::Files(Happened::Focused)) } else { answer }
            }
            ViewEvent::Timer(SEARCH) => {
                self.view.forget_search(self.clock.now());
                self.follow(Did::Done, false)
            }
            ViewEvent::Timer(EDGE) => {
                let Some(at) = self.over else { return Response::none() };
                if self.view.scroll_for_drag(at.x, at.y) {
                    self.answer().timer(EDGE, EDGE_EVERY)
                } else {
                    Response::none()
                }
            }
            ViewEvent::Pressed { .. }
            | ViewEvent::Released { .. }
            | ViewEvent::Moved { .. }
            | ViewEvent::Timer(_)
            | _ => Response::none(),
        }
    }

    fn paint(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        if matches!(self.view.folder().state(), State::Failed(_)) {
            return;
        }
        let part = painter.exposed();
        let part = Part { x: part.x(), y: part.y(), width: part.w(), height: part.h() };
        for item in self.view.items(part) {
            self.paint_item(cx, painter, &item);
        }
    }

    fn drag_over(
        &mut self,
        _cx: &Context<'_>,
        over: Option<&DragOver>,
    ) -> (Verdict, Response<Message>) {
        let (was_at, was_on) = (self.over, self.drop_on);
        self.over = over.map(|over| over.at);
        let on = over.filter(|over| verdict(over) != Verdict::No);
        self.drop_on = on.and_then(|on| self.view.drop_on(on.at.x, on.at.y, self.is_dragged));
        let mut answer = Response::none();
        if self.drop_on != was_on {
            answer = answer.redraw();
        }
        answer = match self.over {
            // As it isn't asked for at rest, it ends where there is nothing more to scroll to.
            Some(at) if was_at != Some(at) => answer.timer(EDGE, EDGE_EVERY),
            Some(_) => answer,
            None => answer.stop_timer(EDGE),
        };
        (over.filter(|_| self.drop_on.is_some()).map_or(Verdict::No, verdict), answer)
    }

    fn dropped(&mut self, _cx: &Context<'_>, _over: &DragOver) -> Taking<Message> {
        match self.target() {
            Some(into) => Taking::read(&TAKEN, move |got| Message::Dropped(into, got)),
            None => Taking::none(),
        }
    }
}
