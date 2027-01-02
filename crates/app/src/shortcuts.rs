//! The window's shortcuts, as the C version has them.

use logic::ViewKind;
use paranoid_ui::{Key, Modifiers};

/// What a key, a button or a menu tells a window to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Back,
    Forward,
    /// To the folder that this one is in.
    Up,
    /// To the home folder, of the machine that is being looked at.
    Home,
    /// To the user's own home folder on this machine, whatever is being looked at.
    HomeHere,
    /// Lets a place be typed.
    Location,
    ToggleHidden,
    ToggleFullPath,
    Terminal,
    NewTab,
    CloseTab,
    /// Has the tab back that was closed last.
    ReopenTab,
    NextTab,
    PreviousTab,
    NewWindow,
    CloseWindow,
    Copy,
    Cut,
    Paste,
    Trash,
    Delete,
    Rename,
    Properties,
    /// Opens what is selected in tabs: folders, and files that an application can show in one.
    OpenInTab,
    Show(ViewKind),
    SortBy(logic::SortBy),
    /// By name, by date, by size, and again.
    NextSort,
    MainMenu,
    /// Tries to reach the folder's machine again.
    Retry,
    /// Logs in to it in a terminal.
    LogIn,
    /// The menu for the folder that is shown.
    FolderMenu,
}

/// The shortcut that these keys are. The file view asks too: what is one is not for it, or
/// Ctrl+1 would be the beginning of a name.
#[must_use]
pub fn shortcut(key: Key, held: Modifiers) -> Option<Command> {
    let Modifiers { shift, ctrl, alt, logo } = held;
    if logo {
        return None;
    }
    // Caps Lock makes a letter large, and changes no shortcut.
    let letter = if let Key::Char(letter) = key { letter.to_ascii_lowercase() } else { '\0' };
    match (ctrl, alt, shift) {
        (true, false, false) if key == Key::PageDown => Some(Command::NextTab),
        (true, false, false) if key == Key::Enter => Some(Command::OpenInTab),
        (true, false, false) if key == Key::PageUp => Some(Command::PreviousTab),
        (true, false, false) => match letter {
            'h' => Some(Command::ToggleHidden),
            'l' => Some(Command::Location),
            't' => Some(Command::NewTab),
            'w' => Some(Command::CloseTab),
            'n' => Some(Command::NewWindow),
            'q' => Some(Command::CloseWindow),
            'c' => Some(Command::Copy),
            'x' => Some(Command::Cut),
            'v' => Some(Command::Paste),
            '1' => Some(Command::Show(ViewKind::Icons)),
            '3' => Some(Command::Show(ViewKind::Compact)),
            _ => None,
        },
        (true, false, true) if letter == 't' => Some(Command::ReopenTab),
        (false, true, false) if key == Key::Enter => Some(Command::Properties),
        (false, true, false) if key == Key::Left => Some(Command::Back),
        (false, true, false) if key == Key::Right => Some(Command::Forward),
        (false, true, false) if key == Key::Up => Some(Command::Up),
        (false, true, false) if key == Key::Home => Some(Command::Home),
        (false, true, false) if letter == 'h' => Some(Command::HomeHere),
        (false, false, false) if key == Key::F(4) => Some(Command::Terminal),
        (false, false, false) if key == Key::F(2) => Some(Command::Rename),
        (false, false, false) if key == Key::Delete => Some(Command::Trash),
        (false, false, true) if key == Key::Delete => Some(Command::Delete),
        _ => None,
    }
}
