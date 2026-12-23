//! Everything that can happen to the program.

use std::sync::Arc;

use base::{Choice, Error, GitFolder};
use client::{Ended, Report, State};
use desktop::{App, DeviceId, DeviceNews};
use details::{Class, Right};
use logic::{Action, Host, Item, Place, SortBy};
use paranoid_ui::{Got, LaunchToken, Rect, TabId, WindowId};
use view::Update;

use crate::drives::{DriveAct, Drives};
use crate::path_bar::Crumb;
use crate::properties::Known;
use crate::shortcuts::Command;
use crate::underway::JobId;

#[derive(Clone, Debug)]
pub enum Message {
    /// From the folder that a tab shows, if it still is at the same visit.
    News {
        window: WindowId,
        visit: u64,
        news: News,
    },
    /// Icons that weren't there when something was drawn are now.
    IconsReady,
    /// The user changed a setting of the desktop.
    DesktopChanged,
    /// Something changed between here and another machine.
    Machine(Host, State),
    /// From the file view.
    Files(Happened),
    /// From the path.
    Path(PathDid),
    Tab(TabDid),
    /// From a button or a menu.
    Do(Command),
    /// From keys that nothing else had a use for.
    Shortcut(Command),
    Escape,
    /// A place was typed.
    Typed,
    /// Goes to the home folder of another machine.
    Connect(Host),
    /// Something in a menu was chosen.
    Chosen(Arc<Chosen>),
    /// The desktop is ready for an application to start.
    Start {
        window: Option<WindowId>,
        token: LaunchToken,
        app: Arc<App>,
        items: Arc<[Item]>,
    },
    /// What is on the clipboard, for a folder that it is to go into.
    Pasted {
        into: Place,
        asked: Asked,
        got: Got,
    },
    /// What is on the clipboard after these files were moved from where it said.
    Moved {
        what: Arc<[Place]>,
        got: Got,
    },
    /// From a job's thread.
    Job(JobId, Arc<Report>),
    /// A job has been at it for a while.
    JobIsSlow(JobId),
    /// The user has had enough of it.
    CancelJob(JobId),
    AnswerJob(JobId, Choice),
    /// A name was typed, in the window that asks for one.
    Named,
    /// These are to be deleted for good.
    Delete {
        window: WindowId,
        what: Arc<[Place]>,
    },
    /// What was read for a Properties window, when it asked for the nth time.
    Known {
        window: WindowId,
        asked: u64,
        known: Arc<Result<Known, Error>>,
    },
    /// A box of the permissions was ticked, or not any more.
    Permit(Class, Right, bool),
    ApplyPermissions,
    /// Devices can be used from now on.
    Drives(Arc<dyn Drives>),
    /// Something about devices has changed, or ended.
    DriveNews(DeviceNews),
    /// From the menu.
    Drive(DeviceId, DriveAct),
    /// The window that asks something about a device has its answer: the nth choice.
    DriveAnswered(usize),
    /// There is a network again: what was lost may be there.
    NetworkUp,
    /// The selected application is the one.
    AppChosen,
    /// Something was read: there is nothing to do.
    Seen,
}

/// What was asked of the clipboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// Files, in any of the formats for them.
    Files,
    /// Which formats there are.
    Formats,
    /// Something in one of them, to be a new file.
    Content,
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

/// What the user did with the path. A rectangle says which button it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathDid {
    Go(Place),
    /// The folders that there is no room for are to be shown.
    More(Vec<Crumb>, Rect),
    Menu(Place, Rect),
}

/// What the user did with a tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabDid {
    Select(TabId),
    Close(TabId),
    /// One is somewhere else in the row.
    Move,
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
    OpenInTab,
    OpenInWindow,
    OpenWith(Arc<App>),
    Run,
    RunInTerminal,
    TerminalHere,
    Action(Box<Action>),
    Cut,
    Copy,
    CopyPath,
    /// Into the folder that is shown.
    Paste,
    /// Into the one item.
    PasteInto,
    Trash,
    Delete,
    Rename,
    Executable,
    CreateFile,
    CreateFolder,
    SortBy(SortBy),
    ToggleHidden,
    /// Asks which.
    OtherApplication,
    Properties,
}
