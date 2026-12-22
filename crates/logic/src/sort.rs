//! The order of names: letters whatever their case, and numbers by their value.

use std::cmp::Ordering;

use unicode_normalization::UnicodeNormalization as _;

/// What `natural_compare` compares, for a name as shown.
#[must_use]
pub fn sort_key(shown: &str) -> String {
    if shown.is_ascii() {
        return shown.to_ascii_lowercase();
    }
    // Decomposed first, so that both spellings of a letter with an accent sort together.
    shown.nfd().flat_map(fold).collect()
}

/// Without case: by way of upper case, which joins what has two small forms, and first of lower
/// case, as the capital ẞ has no other upper case. The ı without a dot stays itself.
fn fold(letter: char) -> impl Iterator<Item = char> {
    let dotless = (letter == 'ı').then_some(letter);
    let others = dotless.is_none().then(|| letter.to_lowercase().flat_map(char::to_uppercase));
    dotless.into_iter().chain(others.into_iter().flatten().flat_map(char::to_lowercase))
}

/// The number at the start: how many zeros lead it, its other digits, and what follows.
fn number(text: &[u8]) -> (usize, &[u8], &[u8]) {
    let zeros = text.iter().take_while(|&&byte| byte == b'0').count();
    let after = text.get(zeros..).unwrap_or_default();
    let digits = after.iter().take_while(|byte| byte.is_ascii_digit()).count();
    let (digits, rest) = after.split_at_checked(digits).unwrap_or_default();
    (zeros, digits, rest)
}

/// Compares two sort keys. Numbers have no limit; of equal ones, the first with fewer zeros in
/// front comes first, if nothing else decides.
#[must_use]
pub fn natural_compare(mut a: &[u8], mut b: &[u8]) -> Ordering {
    let mut zeros = Ordering::Equal;
    loop {
        let (Some((x, rest_a)), Some((y, rest_b))) = (a.split_first(), b.split_first()) else {
            return a.len().cmp(&b.len()).then(zeros);
        };
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let (zeros_a, digits_a, after_a) = number(a);
            let (zeros_b, digits_b, after_b) = number(b);
            let order = digits_a.len().cmp(&digits_b.len()).then_with(|| digits_a.cmp(digits_b));
            if order.is_ne() {
                return order;
            }
            zeros = zeros.then(zeros_a.cmp(&zeros_b));
            (a, b) = (after_a, after_b);
        } else if x == y {
            (a, b) = (rest_a, rest_b);
        } else {
            return x.cmp(y);
        }
    }
}

/// The beginning of a sort key as one number, for sorting many: where two differ, `natural_compare`
/// says the same of the keys. Where they are equal, it is to be asked.
#[must_use]
pub fn natural_start(key: &[u8]) -> u128 {
    let end = key.iter().position(|byte| byte.is_ascii_digit() || *byte == 0);
    let (text, rest) = key.split_at_checked(end.unwrap_or(key.len())).unwrap_or_default();
    let (_, digits, _) = number(rest);
    // A number counts by how long it is, and then by its digits. Any digit stands before or after
    // a letter as another does.
    let length = u8::try_from(digits.len()).ok().filter(|&length| length < u8::MAX);
    let is_number = rest.first().is_some_and(u8::is_ascii_digit);
    let number = is_number.then_some([b'0', length.unwrap_or(u8::MAX)]);
    let digits = if length.is_some() { digits } else { &[] };
    let bytes = text.iter().chain(number.iter().flatten()).chain(digits);
    let mut start = [0; size_of::<u128>()];
    for (to, &from) in start.iter_mut().zip(bytes) {
        *to = from;
    }
    u128::from_be_bytes(start)
}
