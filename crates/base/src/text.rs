//! Text that came as bytes.

use std::borrow::Cow;

/// The bytes as text to be shown, with a replacement character for each byte that isn't UTF-8.
#[must_use]
pub fn to_shown(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        text.push_str(chunk.valid());
        text.extend(chunk.invalid().iter().map(|_| char::REPLACEMENT_CHARACTER));
    }
    text
}

/// Is it a character that nobody sees? Those that turn the direction, join others or choose their form
/// (the usual ones of Unicode's `Default_Ignorable_Code_Point`), and what controls a terminal.
const fn is_unseen(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{ad}'
                | '\u{34f}'
                | '\u{61c}'
                | '\u{115f}'
                | '\u{1160}'
                | '\u{17b4}'
                | '\u{17b5}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{3164}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff9}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e0fff}'
        )
}

/// Does an unseen character belong between these two? In emoji, and in scripts whose letters join.
fn belongs(before: char, unseen: char, after: Option<char>) -> bool {
    let is_picture = |c: char| c >= '\u{2190}' && !is_unseen(c);
    let joins = |c: char| matches!(c, '\u{600}'..='\u{1cff}') && !is_unseen(c);
    match unseen {
        // The form of a picture; also of the digit on a key.
        '\u{fe0e}' | '\u{fe0f}' => is_picture(before) || after == Some('\u{20e3}'),
        '\u{200d}' if is_picture(before) || before == '\u{fe0f}' => after.is_some_and(is_picture),
        '\u{200c}' | '\u{200d}' => joins(before) && after.is_some_and(joins),
        _ => false,
    }
}

/// A name or a path for people. Two that differ look different: a character that nobody would see is
/// shown by its number, except where it belongs.
#[must_use]
pub fn with_unseen(text: &str) -> Cow<'_, str> {
    if !text.contains(is_unseen) {
        return text.into();
    }
    let mut shown = String::with_capacity(text.len().saturating_mul(2));
    let mut before = ' ';
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        if is_unseen(letter) && !belongs(before, letter, letters.peek().copied()) {
            let sign = format!("<U+{:04X}>", u32::from(letter));
            shown.push_str(&sign);
        } else {
            shown.push(letter);
        }
        before = letter;
    }
    shown.into()
}

/// The bytes of a name or a path, for people: as [`to_shown`], and as [`with_unseen`].
#[must_use]
pub fn to_name(bytes: &[u8]) -> String {
    with_unseen(&to_shown(bytes)).into_owned()
}

/// The start of `text`, of at most `max` bytes and whole characters.
#[must_use]
pub fn cut(text: &str, max: usize) -> &str {
    text.get(..text.floor_char_boundary(max)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_unseen_is_passed_over() {
        for (name, shown) in [
            ("report.pdf", "report.pdf"),
            ("re\u{ad}port.pdf", "re<U+00AD>port.pdf"),
            ("exe.\u{202e}fdp.sh", "exe.<U+202E>fdp.sh"),
            ("a\nb\u{7f}", "a<U+000A>b<U+007F>"),
            ("a\u{200d}b\u{fe0f}", "a<U+200D>b<U+FE0F>"),
            ("\u{feff}x\u{3164}", "<U+FEFF>x<U+3164>"),
            ("Grüße 日本 файл", "Grüße 日本 файл"),
            // A family, an eye in a bubble, a heart, and a key.
            ("👩\u{200d}👧.png", "👩\u{200d}👧.png"),
            ("👁\u{fe0f}\u{200d}🗨\u{fe0f}", "👁\u{fe0f}\u{200d}🗨\u{fe0f}"),
            ("1\u{fe0f}\u{20e3}", "1\u{fe0f}\u{20e3}"),
            // Persian and Hindi need them; not at the end.
            ("می\u{200c}خواهم", "می\u{200c}خواهم"),
            ("क\u{94d}\u{200d}ष", "क\u{94d}\u{200d}ष"),
            ("می\u{200c}", "می<U+200C>"),
            ("❤\u{fe0f}\u{fe0f}", "❤\u{fe0f}<U+FE0F>"),
            ("👩\u{200d}", "👩<U+200D>"),
        ] {
            assert_eq!(with_unseen(name), shown, "{name:?}");
        }
        assert_eq!(to_name(b"a\xff\n"), "a\u{fffd}<U+000A>");
    }
}
