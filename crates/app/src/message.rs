//! Everything that can happen to the program.

use std::sync::Arc;

use base::{Choice, Error, GitFolder};
use client::{EditNews, Ended, Report, Settle, State};
use desktop::{App, DeviceId, DeviceNews};
use details::{Class, Right};
use logic::{Action, Host, Item, Place, SortBy};
use paranoid_ui::{DragEnd, EmbedNews, Got, LaunchToken, Rect, TabId, Wanted, WindowId};
use view::Update;

use crate::documents::{At, Then};
use crate::dragging::Dragged;
use crate::drives::{DriveAct, Drives};
use crate::jobs::Work;
use crate::properties::Known;
use crate::shortcuts::Command;
use crate::tab_moves::Pulled;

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
    /// Some window wants the tab that is dragged out of this one.
    TabWanted(Pulled, Wanted),
    TabDragEnded(Pulled, DragEnd),
    /// A tab was dropped on the window: before the nth of its tabs, or anywhere else.
    TabCame(Got, Option<usize>),
    /// From the application that shows a file in this tab.
    Embedded {
        window: WindowId,
        tab: TabId,
        news: EmbedNews,
    },
    /// The user closes the window.
    CloseWindow,
    /// Files that were shown in tabs are closed, or one of them stays.
    DocumentsClosed {
        /// The one that the user is in.
        window: WindowId,
        documents: Arc<[At]>,
        stays: Option<At>,
        /// What they were to be closed for.
        then: Then,
    },
    /// What the user wants of a file that is shown in this tab.
    Document {
        window: WindowId,
        tab: TabId,
        did: DocumentDid,
    },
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
        /// The numbers of those that are watched copies, in the same order.
        copies: Arc<[u64]>,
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
    Job(Work, Arc<Report>),
    /// Another program wants the files of this drag: they have to be fetched.
    DragWanted(Arc<Dragged>, Wanted),
    DragEnded(Arc<Dragged>, DragEnd),
    /// Something was dropped, to go into this folder.
    Dropped(Place, Got),
    /// The user has said what is to be done with it.
    DropChosen {
        is_move: bool,
        what: Arc<[Place]>,
        into: Place,
    },
    /// A job has been at it for a while.
    JobIsSlow(Work),
    /// The user has had enough of it.
    CancelJob(Work),
    AnswerJob(Work, Choice),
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
    /// Something about files of other machines that are open here.
    Edit(Arc<EditNews>),
    /// Shows where the file with this number came from.
    ShowEdited(u64),
    /// What to do with what an earlier Quoin didn't send. True: and shows it.
    Settle(Settle, bool),
    /// This was in the status line for long enough.
    Passed(String),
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

/// What the user wants when the application that shows a file is in trouble.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentDid {
    OpenAgain,
    /// The user is asked first.
    AskToEnd,
    /// The application is to end, with all that it has open.
    End,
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
