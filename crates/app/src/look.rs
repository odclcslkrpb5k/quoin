//! Colours of Quoin's own, beside those of the theme.

use base::GitState;
use paranoid_ui::Color;

/// Behind a name, for what git says of it: the user's choice of 2026-11-01. Pale for a light theme,
/// deep for a dark one, so that the theme's text can be read on it.
pub(crate) fn git_color(state: GitState, is_dark: bool) -> Option<Color> {
    let (light, dark) = match state {
        GitState::None | GitState::Ignored => return None,
        // Pale blue.
        GitState::Untracked => (Color::rgb(0xd6, 0xea, 0xff), Color::rgb(0x23, 0x40, 0x5e)),
        // Light green.
        GitState::Added => (Color::rgb(0xcc, 0xf2, 0xcc), Color::rgb(0x24, 0x50, 0x2c)),
        // Yellow.
        GitState::Staged => (Color::rgb(0xff, 0xf2, 0xa8), Color::rgb(0x5a, 0x52, 0x18)),
        // Orange.
        GitState::Modified => (Color::rgb(0xff, 0xd8, 0xa8), Color::rgb(0x66, 0x40, 0x1a)),
        // Red.
        GitState::Conflict => (Color::rgb(0xff, 0xb3, 0xb3), Color::rgb(0x6e, 0x26, 0x26)),
    };
    Some(if is_dark { dark } else { light })
}
