//! Tabs that are dragged out of a window: into another one, or into a new one of their own.
//!
//! The other window is mostly another process, as each start of Quoin is one. So a tab travels as text,
//! and it is gone here only once another window has asked for that text after the drop. A tab that is
//! there twice is better than none.

use std::hash::{BuildHasher as _, RandomState};

use logic::{MovedTab, format_moved_tab, parse_moved_tab};
use paranoid_ui::{Accept, Action, Drag, DragEnd, Got, Program, TabId, UiError, Wanted, WindowId};

use crate::message::Message;
use crate::quoin::Quoin;

/// What a dragged tab is offered as. A Quoin that writes it differently must use another number here:
/// one that couldn't read it would take the tab and show none.
pub(crate) const TAB: &str = "x-special/quoin-tab-1";

/// Which drag of a tab something is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pulled {
    /// As it is in the text: no other drag of any Quoin has the same, but for a chance of one in 2^64.
    pub(crate) mark: u64,
    pub(crate) tab: TabId,
}

/// A tab that some window has asked for after the drop.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Taken {
    pub(crate) mark: u64,
    window: WindowId,
    tab: TabId,
    /// It was the window that it came from.
    is_back: bool,
}

pub(crate) fn accept() -> Accept {
    Accept::first_of(&[TAB]).actions(&[Action::Move])
}

/// The drag for a tab that is pulled out of its bar. Nothing but our own format is offered: a program
/// that takes any drop then asks for nothing, and the tab stays.
pub(crate) fn pull(tab: TabId) -> Drag<Message> {
    // The hasher's keys are random.
    let pulled = Pulled { mark: RandomState::new().hash_one(0_u8), tab };
    Drag::new()
        .later(TAB, move |wanted| Message::TabWanted(pulled, wanted))
        .actions(&[Action::Move])
        .fine_anywhere()
        .on_end(move |end| Message::TabDragEnded(pulled, end))
}

impl Quoin {
    /// Some window wants the tab that is dragged.
    pub(crate) fn tab_wanted(&mut self, id: WindowId, pulled: Pulled, wanted: &Wanted) {
        let tab = self.windows.get_mut(&id).and_then(|window| window.tab_mut(pulled.tab));
        // The application's view can't be handed over yet, and a tab without it would be another.
        let Some(tab) = tab.filter(|tab| tab.document.is_none()) else { return wanted.give(None) };
        let text = format_moved_tab(&tab.moved(pulled.mark));
        if wanted.is_dropped() && self.taken.iter().all(|taken| taken.mark != pulled.mark) {
            let Pulled { mark, tab } = pulled;
            self.taken.push(Taken { mark, window: id, tab, is_back: false });
        }
        wanted.give(Some(text.into_bytes()));
    }

    /// A tab was dropped on a window: before the nth of its tabs, or anywhere else in it.
    pub(crate) fn tab_came(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        got: &Got,
        before: Option<usize>,
    ) -> Result<(), UiError> {
        let Got::Data { bytes, .. } = got else { return Ok(()) };
        let Some(moved) = parse_moved_tab(bytes) else {
            return self.say(program, id, "What was dropped is no tab of Quoin's");
        };
        let own = self.taken.iter_mut().find(|own| own.mark == moved.mark && own.window == id);
        if let Some(own) = own {
            own.is_back = true;
            let tab = own.tab;
            return match before {
                Some(before) => self.move_tab(program, id, tab, before),
                None => Ok(()),
            };
        }
        self.show_moved(program, id, moved, before)?;
        // The user goes on with it here.
        program.raise(id);
        Ok(())
    }

    /// A tab goes before the nth of its own window.
    fn move_tab(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        tab: TabId,
        before: usize,
    ) -> Result<(), UiError> {
        let (Some(window), Some(ui)) = (self.windows.get_mut(&id), program.window(id)) else {
            return Ok(());
        };
        ui.move_tab(window.parts.bar, tab, before)?;
        window.follow_order(ui)
    }

    fn show_moved(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        moved: MovedTab,
        at: Option<usize>,
    ) -> Result<(), UiError> {
        let tab = self.open_tab(program, id, &moved.place, Vec::new(), true, at)?;
        let window = self.windows.get_mut(&id);
        if let Some(tab) = window.and_then(|window| window.tab_mut(tab?)) {
            tab.take_on(moved);
        }
        self.show_window(program, id)
    }

    /// The drag of a tab is over.
    pub(crate) fn tab_drag_ended(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        pulled: Pulled,
        end: DragEnd,
    ) -> Result<(), UiError> {
        let at = self.taken.iter().position(|taken| taken.mark == pulled.mark);
        let taken = at.map(|at| self.taken.swap_remove(at));
        let is_moved = match (end, taken) {
            // The user gave up; or the tab may be there or not, and stays to be sure; or it came back.
            (DragEnd::Cancelled | DragEnd::Lost { .. }, _)
            | (_, Some(Taken { is_back: true, .. })) => return Ok(()),
            (DragEnd::Dropped(_), Some(_)) => true,
            // Nobody took it, or a program that takes anything and asked for nothing.
            (DragEnd::Dropped(_), None) | (DragEnd::Nowhere | DragEnd::Refused, _) => false,
        };
        let Some(window) = self.windows.get_mut(&id) else { return Ok(()) };
        let (is_only, showing) = (window.tabs.len() <= 1, window.showing);
        let Some(tab) = window.tab_mut(pulled.tab) else { return Ok(()) };
        if tab.document.is_some() {
            return self.say(program, id, "A tab with an open file can't go to another window yet");
        }
        if !is_moved {
            // Alone in its window, it is in one of its own.
            if is_only {
                return Ok(());
            }
            let moved = tab.moved(pulled.mark);
            let Some(new) = self.open_window(program, &moved.place, showing)? else {
                return Ok(());
            };
            self.show_moved(program, new, moved, None)?;
        }
        self.tab_left(program, id, pulled.tab)
    }

    /// Takes a tab away that is in another window now. A window without any closes.
    fn tab_left(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        tab: TabId,
    ) -> Result<(), UiError> {
        let (Some(window), Some(ui)) = (self.windows.get_mut(&id), program.window(id)) else {
            return Ok(());
        };
        if window.tabs.len() <= 1 {
            program.close(id);
            return Ok(());
        }
        window.take_tab(ui, tab)?;
        window.stop_typing(ui)?;
        self.show_window(program, id)
    }
}
