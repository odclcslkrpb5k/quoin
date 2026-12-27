//! Pictures for buttons that say what they do without a word, in the colour of the text beside them.
//!
//! Drawn for Quoin, and written to be given to the toolkit as it is: nothing here but the toolkit's own types,
//! and a character for each pixel, as its other small drawings have. No font and no icon theme can lack them.

use paranoid_ui::{Image, Size};

/// How wide and high each is: with the edge of a button around it, about as high as a line of text makes one.
const SIDE: usize = 16;

/// Rows from the top, `#` where there is ink.
type Drawing = [&'static [u8; SIDE]; SIDE];

/// Three lines, as a menu has: what most programs put on this button.
const MENU: Drawing = [
    b"................",
    b"................",
    b"................",
    b".##############.",
    b".##############.",
    b"................",
    b"................",
    b".##############.",
    b".##############.",
    b"................",
    b"................",
    b".##############.",
    b".##############.",
    b"................",
    b"................",
    b"................",
];

/// A pencil with its tip at the lower left, where it writes. The light line sets off its end.
const PENCIL: Drawing = [
    b"................",
    b"...........##...",
    b"..........####..",
    b".........#.####.",
    b"........###.###.",
    b".......#####.#..",
    b"......#######...",
    b".....#######....",
    b"....#######.....",
    b"...#######......",
    b"..#.#####.......",
    b"..#..###........",
    b".#....#.........",
    b".##.##..........",
    b".###............",
    b"................",
];

/// What a button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Symbol {
    /// Opens the menu of the whole window.
    Menu,
    /// Lets the user change what is written here.
    Edit,
}

impl Symbol {
    /// For a button whose text has this colour: its red, green and blue. It has no background.
    pub(crate) fn image(self, [red, green, blue]: [u8; 3]) -> Image {
        let drawing = match self {
            Self::Menu => &MENU,
            Self::Edit => &PENCIL,
        };
        let pixel = |&sign: &u8| match sign {
            b'#' => [red, green, blue, u8::MAX],
            _ => [0; 4],
        };
        let side = i32::try_from(SIDE).unwrap_or(0);
        let pixels = drawing.iter().flat_map(|row| row.iter()).map(pixel).collect();
        // The type of a drawing says that there is a pixel for each place.
        Image::new(Size::new(side, side), pixels).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbols_have_the_colour_that_was_asked_for_and_nothing_else() {
        let ink = [10, 20, 30, 255];
        for symbol in [Symbol::Menu, Symbol::Edit] {
            let image = symbol.image([10, 20, 30]);
            assert_eq!(image.size(), Size::new(16, 16), "{symbol:?}");
            let count = |wanted: [u8; 4]| image.pixels().iter().filter(|&&p| p == wanted).count();
            assert!(count(ink) > 40, "{symbol:?}");
            assert_eq!(count(ink) + count([0; 4]), 256, "{symbol:?}");
        }
    }
}
