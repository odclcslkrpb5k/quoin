//! What is known of an `AppImage`: the answer of the program that reads it, and the name to show.

/// What the answer starts with.
const MAGIC: &[u8] = b"QUOIN-APPIMAGE 1\n";
/// The most that a name or a version may have, in bytes.
const TEXT_MAX: usize = 1024;
/// The largest icon in it, in pixels either way.
pub const APP_ICON_MAX: u32 = 256;
/// The longest an answer can be.
pub const APP_ANSWER_MAX: usize = 270_000;
/// How an `AppImage` is named, in any case.
const SUFFIX: &str = ".appimage";
/// What marks a version as one before the release.
const EARLY: [&str; 7] = ["alpha", "beta", "rc", "pre", "preview", "dev", "nightly"];

/// Pixels, each `0xAARRGGBB` with its colours multiplied by its opacity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    /// Row by row, from the top.
    pub pixels: Vec<u32>,
}

/// What an `AppImage` says of itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppAbout {
    pub name: Option<String>,
    pub version: Option<String>,
    pub icon: Option<Pixels>,
}

/// Is it named like an `AppImage`?
#[must_use]
pub fn is_app_image(name: &str) -> bool {
    name.len() > SUFFIX.len() && without_suffix(name).is_some()
}

fn without_suffix(name: &str) -> Option<&str> {
    let (stem, end) = name.split_at_checked(name.len().checked_sub(SUFFIX.len())?)?;
    end.eq_ignore_ascii_case(SUFFIX).then_some(stem)
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn number(&mut self) -> Option<u32> {
        self.take(4)?.try_into().ok().map(u32::from_le_bytes)
    }

    /// Text without control characters; the inner `None` when it is empty.
    fn text(&mut self) -> Option<Text> {
        let length = usize::try_from(self.number()?).ok().filter(|&length| length <= TEXT_MAX)?;
        let text = std::str::from_utf8(self.take(length)?).ok()?;
        let is_plain = !text.bytes().any(|byte| byte < b' ');
        is_plain.then(|| Text(Some(text.to_owned()).filter(|text| !text.is_empty())))
    }
}

struct Text(Option<String>);

impl AppAbout {
    /// Reads the whole answer. It comes from a program that read a stranger's file, so nothing about
    /// it is taken on trust: `None` if anything is wrong.
    #[must_use]
    pub fn parse(answer: &[u8]) -> Option<Self> {
        let mut reader = Reader(answer.strip_prefix(MAGIC)?);
        let (Text(name), Text(version)) = (reader.text()?, reader.text()?);
        let (width, height) = (reader.number()?, reader.number()?);
        if width > APP_ICON_MAX || height > APP_ICON_MAX || (width == 0) != (height == 0) {
            return None;
        }
        let count = usize::try_from(width.checked_mul(height)?).ok()?;
        let (pixels, rest) = reader.0.as_chunks::<4>();
        if pixels.len() != count || !rest.is_empty() {
            return None;
        }
        let pixels: Vec<u32> = pixels.iter().map(|pixel| u32::from_ne_bytes(*pixel)).collect();
        // No colour is brighter than its pixel's opacity allows.
        let is_right = |pixel: &u32| {
            let [alpha, red, green, blue] = pixel.to_be_bytes();
            red.max(green).max(blue) <= alpha
        };
        if !pixels.iter().all(is_right) {
            return None;
        }
        let icon = (width > 0).then_some(Pixels { width, height, pixels });
        Some(Self { name, version, icon })
    }

    /// What to show in place of the file's name, such as "Krita 5.2"; `None` if it has no name.
    /// The version in the file's name comes first: upstream names its files more exactly than it
    /// fills in what is inside ("26.3rc2" against "26.3.0").
    #[must_use]
    pub fn label(&self, file: &str) -> Option<String> {
        let name = self.name.as_deref()?;
        let version = version_in_name(file).or(self.version.as_deref());
        Some(match version.filter(|version| !name.contains(version)) {
            Some(version) => format!("{name} {version}"),
            None => name.to_owned(),
        })
    }
}

fn is_between(letter: char) -> bool {
    matches!(letter, '_' | '-' | ' ')
}

/// How long the digits at the start of `text` are.
fn digits(text: &str) -> usize {
    text.bytes().take_while(u8::is_ascii_digit).count()
}

/// `text` after digits with at least one more ".digits"; `None` if it doesn't start with that.
fn after_dotted(text: &str) -> Option<&str> {
    let mut rest = text.get(digits(text)..).filter(|_| digits(text) > 0)?;
    let mut has_dot = false;
    while let Some(next) = rest.strip_prefix('.').filter(|next| digits(next) > 0) {
        rest = next.get(digits(next)..)?;
        has_dot = true;
    }
    has_dot.then_some(rest)
}

/// `text` after a mark such as "rc2", "-alpha" or ".beta.1", if it starts with one.
fn after_early(text: &str) -> &str {
    let marked = || {
        let mark = text.strip_prefix(['-', '.']).unwrap_or(text);
        let end = mark.find(|letter: char| !letter.is_ascii_alphabetic()).unwrap_or(mark.len());
        let (word, rest) = mark.split_at_checked(end)?;
        if !EARLY.iter().any(|early| early.eq_ignore_ascii_case(word)) {
            return None;
        }
        let rest = rest.strip_prefix('.').filter(|rest| digits(rest) > 0).unwrap_or(rest);
        rest.get(digits(rest)..)
    };
    marked().unwrap_or(text)
}

/// The version in an `AppImage`'s file name: the first part that is digits with a dot in them, after
/// a "v" or not, with what marks it as an early one.
fn version_in_name(file: &str) -> Option<&str> {
    let stem = without_suffix(file).unwrap_or(file);
    let starts = std::iter::once(0).chain(
        stem.char_indices()
            .filter(|(_, letter)| is_between(*letter))
            .map(|(at, _)| at.saturating_add(1)),
    );
    starts.filter_map(|at| stem.get(at..)).find_map(|part| {
        let part = part.strip_prefix(['v', 'V']).unwrap_or(part);
        let rest = after_early(after_dotted(part)?);
        let is_whole = rest.chars().next().is_none_or(is_between);
        part.get(..part.len().checked_sub(rest.len())?).filter(|_| is_whole)
    })
}

impl Pixels {
    /// Made to fit a square of `side`, in its middle, with nothing around it. Never made larger.
    #[must_use]
    pub fn in_square(&self, side: u32) -> Self {
        let mut square = Self { width: side, height: side, pixels: Vec::new() };
        let larger = self.width.max(self.height).max(1);
        // How many of its pixels one here stands for, as a fraction: `larger / shown`.
        let shown = larger.min(side).max(1);
        let length = |own: u32| scaled(own, shown, larger).max(1);
        let (width, height) = (length(self.width), length(self.height));
        let start = |length: u32| side.saturating_sub(length) / 2;
        let (left, top) = (start(width), start(height));
        for y in 0..side {
            let row = y.checked_sub(top).filter(|&row| row < height);
            for x in 0..side {
                let column = x.checked_sub(left).filter(|&column| column < width);
                let pixel = row.zip(column).map(|(row, column)| {
                    self.average(span(column, width, self.width), span(row, height, self.height))
                });
                square.pixels.push(pixel.unwrap_or_default());
            }
        }
        square
    }

    /// The mean of the pixels in an area.
    fn average(&self, columns: std::ops::Range<u32>, rows: std::ops::Range<u32>) -> u32 {
        let mut sums = [0_u32; 4];
        let mut count = 0_u32;
        for y in rows {
            for x in columns.clone() {
                let at = y.checked_mul(self.width).and_then(|at| at.checked_add(x));
                let pixel = at.and_then(|at| self.pixels.get(usize::try_from(at).ok()?));
                for (sum, part) in sums.iter_mut().zip(pixel.unwrap_or(&0).to_be_bytes()) {
                    *sum = sum.saturating_add(u32::from(part));
                }
                count = count.saturating_add(1);
            }
        }
        let mean = |sum: u32| {
            let nearest = sum.saturating_add(count / 2).checked_div(count).unwrap_or_default();
            u8::try_from(nearest).unwrap_or(u8::MAX)
        };
        u32::from_be_bytes(sums.map(mean))
    }
}

/// `length * numerator / denominator`, to the nearest.
fn scaled(length: u32, numerator: u32, denominator: u32) -> u32 {
    let product = u64::from(length).saturating_mul(u64::from(numerator));
    let half = u64::from(denominator / 2);
    let nearest = product.saturating_add(half).checked_div(u64::from(denominator));
    nearest.and_then(|nearest| u32::try_from(nearest).ok()).unwrap_or(u32::MAX)
}

/// Which of `from` pixels the one at `at` of `to` stands for: at least one.
fn span(at: u32, to: u32, from: u32) -> std::ops::Range<u32> {
    let edge = |at: u32| {
        let edge = u64::from(at).saturating_mul(u64::from(from)).checked_div(u64::from(to));
        edge.and_then(|edge| u32::try_from(edge).ok()).unwrap_or(from)
    };
    let start = edge(at);
    start..edge(at.saturating_add(1)).max(start.saturating_add(1))
}
