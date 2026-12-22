//! A command line's words, with a shell's quoting and none of its other powers.

/// Splits `text` as a shell does: blanks between words, quotes, backslashes and `#` comments.
/// Everything else, such as `$`, `;` and `|`, is a character like any other.
///
/// # Errors
/// If a quote or a backslash has no end, or there is no word.
pub fn split_words(text: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut letters = text.chars();
    let mut before = ' ';
    while let Some(letter) = letters.next() {
        let mut last = letter;
        match letter {
            ' ' | '\t' | '\n' => words.extend(word.take()),
            '#' if matches!(before, ' ' | '\n') => {
                last = letters.find(|&letter| letter == '\n').unwrap_or(letter);
            }
            '\\' => match letters.next() {
                None => return Err("it ends with a \\".to_owned()),
                // The line goes on.
                Some('\n') => last = '\n',
                Some(escaped) => {
                    word.get_or_insert_default().push(escaped);
                    last = escaped;
                }
            },
            '\'' | '"' => quoted(letter, &mut letters, word.get_or_insert_default())?,
            _ => word.get_or_insert_default().push(letter),
        }
        before = last;
    }
    words.extend(word);
    if words.is_empty() { Err("it is empty".to_owned()) } else { Ok(words) }
}

/// The rest of a quoted part, whose first quote was read. In '...' nothing is special; in "..." a
/// backslash is, but only before what would be special there.
fn quoted(quote: char, letters: &mut std::str::Chars<'_>, word: &mut String) -> Result<(), String> {
    let no_end = || format!("a {quote} has no end");
    loop {
        let letter = letters.next().ok_or_else(no_end)?;
        if letter == quote {
            return Ok(());
        }
        if letter == '\\' && quote == '"' {
            let next = letters.next().ok_or_else(no_end)?;
            if !matches!(next, '"' | '\\' | '`' | '$' | '\n') {
                word.push(letter);
            }
            word.push(next);
        } else {
            word.push(letter);
        }
    }
}
