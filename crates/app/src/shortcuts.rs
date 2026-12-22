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
    Home,
    ToggleHidden,
    Terminal,
    NewWindow,
    CloseWindow,
    Copy,
    Cut,
    Show(ViewKind),
    /// By name, by date, by size, and again.
    NextSort,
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
        (true, false, false) => match letter {
            'h' => Some(Command::ToggleHidden),
            'n' => Some(Command::NewWindow),
            // With one tab in a window, closing that is closing the window.
            'q' | 'w' => Some(Command::CloseWindow),
            'c' => Some(Command::Copy),
            'x' => Some(Command::Cut),
            '1' => Some(Command::Show(ViewKind::Icons)),
            '3' => Some(Command::Show(ViewKind::Compact)),
            _ => None,
        },
        (false, true, false) if key == Key::Left => Some(Command::Back),
        (false, true, false) if key == Key::Right => Some(Command::Forward),
        (false, true, false) if key == Key::Up => Some(Command::Up),
        (false, true, false) if key == Key::Home => Some(Command::Home),
        (false, false, false) if key == Key::F(4) => Some(Command::Terminal),
        _ => None,
    }
}
