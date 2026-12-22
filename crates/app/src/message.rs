//! Everything that can happen to the program.

use std::sync::Arc;

use base::GitFolder;
use client::Ended;
use desktop::App;
use logic::{Action, Item, Place, SortBy};
use paranoid_ui::{LaunchToken, Rect, WindowId};
use view::Update;

use crate::shortcuts::Command;

#[derive(Clone, Debug)]
pub enum Message {
    /// From the folder that a window shows, if it still is at the same visit.
    News {
        window: WindowId,
        visit: u64,
        news: News,
    },
    /// Icons that weren't there when something was drawn are now.
    IconsReady,
    /// The user changed a setting of the desktop.
    DesktopChanged,
    /// From the file view.
    Files(Happened),
    Do(Command),
    /// Something in a menu was chosen.
    Chosen(Arc<Chosen>),
    /// The desktop is ready for an application to start.
    Start {
        window: Option<WindowId>,
        token: LaunchToken,
        app: Arc<App>,
        items: Arc<[Item]>,
    },
}

/// News of a folder, with its entries made into rows already.
#[derive(Clone, Debug)]
pub enum News {
    Rows(Update),
    Git(GitFolder),
    Lost(Ended),
}

/// What the user did in the file view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Happened {
    /// What the status line says may be different.
    Changed,
    /// What is selected is to be opened.
    Open,
    /// A menu is to be shown: by this part of the view, or at the pointer.
    Menu(Option<Rect>),
    /// The window is used again.
    Focused,
}

/// What was chosen in a menu, with what it is for: the folder may be another by then.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chosen {
    pub act: Act,
    /// As the menu had it, for messages.
    pub label: String,
    pub items: Arc<[Item]>,
    /// The folder that was shown.
    pub here: Place,
}

/// Something to do with items.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    Open,
    OpenInWindow,
    OpenWith(Arc<App>),
    Run,
    RunInTerminal,
    TerminalHere,
    Action(Box<Action>),
    Cut,
    Copy,
    CopyPath,
    SortBy(SortBy),
    ToggleHidden,
    /// Not in this version yet: shown, so that nothing is thought forgotten, but can't be chosen.
    Later,
}
