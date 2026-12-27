//! Reading `git status --porcelain=v2 -z --branch`, strictly: anything that isn't what git's
//! documentation has is refused whole. Pure, and fuzzed: file names are anybody's.

use std::ffi::{OsStr, OsString};
use std::fmt::Write;
use std::os::unix::ffi::OsStrExt;

use base::{Error, GitState, Kind, check_name, to_shown};

/// How many characters of a commit's name are shown.
const SHORT_COMMIT: usize = 7;

/// What git said of a work tree, or a part of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status<'a> {
    /// The branch; `None` when it is detached from any.
    head: Option<String>,
    /// The commit; `None` before the first.
    commit: Option<&'a str>,
    upstream: Option<String>,
    /// Commits that the upstream doesn't have, and that only it has.
    ahead: u32,
    behind: u32,
    conflicts: u32,
    modified: u32,
    staged: u32,
    untracked: u32,
    /// From the top of the work tree. A folder that is untracked or ignored as a whole ends in a slash.
    paths: Vec<(&'a [u8], GitState)>,
}

fn unexpected(what: &str) -> Error {
    Error::new(Kind::InvalidData, format!("Unexpected git output: {what}"))
}

/// A path that stays below where it starts. Of a folder it ends in a slash, if `may_be_folder`.
fn is_path(path: &[u8], may_be_folder: bool) -> bool {
    let path = if may_be_folder { path.strip_suffix(b"/").unwrap_or(path) } else { path };
    path.split(|&byte| byte == b'/').all(|part| !matches!(part, b"" | b"." | b".."))
}

/// What follows the first `count` words of `record`.
fn after_words(record: &[u8], count: usize) -> Option<&[u8]> {
    let mut words = record.splitn(count.saturating_add(1), |&byte| byte == b' ');
    if !words.by_ref().take(count).all(|word| !word.is_empty()) {
        return None;
    }
    words.next()
}

/// The two letters for the index and the work tree.
fn letters(record: &[u8]) -> Option<(u8, u8)> {
    let known = |letter: &u8| b".MTADRCU".contains(letter);
    match record {
        [_, b' ', index, tree, b' ', ..] if known(index) && known(tree) => Some((*index, *tree)),
        _ => None,
    }
}

/// `+12` or `-3`, whichever `sign` it has to have.
fn count(word: &[u8], sign: u8) -> Option<u32> {
    let digits = word.strip_prefix(&[sign])?;
    if !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    str::from_utf8(digits).ok()?.parse().ok()
}

fn commit(value: &[u8]) -> Option<&str> {
    let is_one = (4..=64).contains(&value.len()) && value.iter().all(u8::is_ascii_hexdigit);
    is_one.then(|| str::from_utf8(value).ok())?
}

impl<'a> Status<'a> {
    /// Reads git's output.
    ///
    /// # Errors
    /// `InvalidData` for anything that isn't as documented.
    pub fn read(output: &'a [u8]) -> Result<Self, Error> {
        let mut status = Self::default();
        let Some(all) = output.strip_suffix(&[0]) else {
            return if output.is_empty() { Ok(status) } else { Err(unexpected("unterminated")) };
        };
        let mut records = all.split(|&byte| byte == 0);
        while let Some(record) = records.next() {
            match record {
                [b'#', b' ', header @ ..] => status.header(header)?,
                [b'1', b' ', ..] => status.changed(record, 8)?,
                [b'2', b' ', ..] => {
                    status.changed(record, 9)?;
                    // Where it was: gone from there, and that is staged.
                    let from = records.next().filter(|from| is_path(from, false));
                    status
                        .paths
                        .push((from.ok_or_else(|| unexpected("rename"))?, GitState::Staged));
                }
                [b'u', b' ', ..] => status.changed(record, 10)?,
                [mark @ (b'?' | b'!'), b' ', path @ ..] => {
                    if !is_path(path, true) {
                        return Err(unexpected("path"));
                    }
                    let is_untracked = *mark == b'?';
                    self::add(&mut status.untracked, is_untracked);
                    let state = if is_untracked { GitState::Untracked } else { GitState::Ignored };
                    status.paths.push((path, state));
                }
                [] | [_, b' ', ..] => return Err(unexpected("record type")),
                _ => return Err(unexpected("record")),
            }
        }
        Ok(status)
    }

    fn header(&mut self, header: &'a [u8]) -> Result<(), Error> {
        let mut halves = header.splitn(2, |&byte| byte == b' ');
        let (name, value) = (halves.next().unwrap_or_default(), halves.next().unwrap_or_default());
        match name {
            _ if value.is_empty() => {}
            b"branch.oid" if value == b"(initial)" => self.commit = None,
            b"branch.oid" => {
                self.commit = Some(commit(value).ok_or_else(|| unexpected("commit id"))?);
            }
            b"branch.head" => self.head = (value != b"(detached)").then(|| to_shown(value)),
            b"branch.upstream" => self.upstream = Some(to_shown(value)),
            b"branch.ab" => {
                let mut words = value.split(|&byte| byte == b' ');
                let ahead = words.next().and_then(|word| count(word, b'+'));
                let behind = words.next().and_then(|word| count(word, b'-'));
                let (Some(ahead), Some(behind), None) = (ahead, behind, words.next()) else {
                    return Err(unexpected("ahead/behind"));
                };
                (self.ahead, self.behind) = (ahead, behind);
            }
            _ => {} // nothing we use, such as the number of stashes
        }
        Ok(())
    }

    /// A record of something tracked, with `words` before its path.
    fn changed(&mut self, record: &'a [u8], words: usize) -> Result<(), Error> {
        let path = after_words(record, words).filter(|path| is_path(path, false));
        let (Some(path), Some((index, tree))) = (path, letters(record)) else {
            return Err(unexpected("changed entry"));
        };
        let state = if record.starts_with(b"u") {
            add(&mut self.conflicts, true);
            GitState::Conflict
        } else {
            add(&mut self.staged, index != b'.');
            add(&mut self.modified, tree != b'.');
            match (index, tree) {
                (_, tree) if tree != b'.' => GitState::Modified,
                (b'A', _) => GitState::Added,
                _ if record.starts_with(b"2") => GitState::Added,
                (b'.', _) => return Ok(()),
                _ => GitState::Staged,
            }
        };
        self.paths.push((path, state));
        Ok(())
    }

    /// Before the first commit?
    pub(super) const fn has_commit(&self) -> bool {
        self.commit.is_some()
    }

    /// The branch that this one follows.
    #[must_use]
    pub fn upstream(&self) -> Option<&str> {
        self.upstream.as_deref()
    }

    /// The states of what is in `folder`, whose path is from the top and empty for the top itself: the
    /// names whose state is another than all the others', in order, and that of the others.
    #[must_use]
    pub fn in_folder(&self, folder: &OsStr) -> (Vec<(OsString, GitState)>, GitState) {
        let mut others = GitState::None;
        let mut names: Vec<(&[u8], GitState)> = Vec::new();
        let folder = folder.as_bytes();
        for &(path, state) in &self.paths {
            let Some(rest) = below(path, folder) else {
                // The folder may be in one, or be one, that is untracked or ignored as a whole.
                if path
                    .strip_suffix(b"/")
                    .is_some_and(|whole| whole == folder || below(folder, whole).is_some())
                {
                    others = state;
                }
                continue;
            };
            let mut parts = rest.splitn(2, |&byte| byte == b'/');
            let name = parts.next().unwrap_or_default();
            // Something ignored deeper down says nothing about the folder that it is in.
            let is_deeper = parts.next().is_some_and(|deeper| !deeper.is_empty());
            // A repository can have a name that no file here can: there is nothing to show it at.
            if !(is_deeper && state == GitState::Ignored)
                && check_name(OsStr::from_bytes(name)).is_ok()
            {
                names.push((name, state));
            }
        }
        // The most urgent state of each name comes first, and stays.
        names.sort_unstable_by(|a, b| a.0.cmp(b.0).then(b.1.cmp(&a.1)));
        names.dedup_by_key(|entry| entry.0);
        let owned = |(name, state)| (OsStr::from_bytes(name).to_owned(), state);
        (names.into_iter().map(owned).collect(), others)
    }

    /// The state of one path from the top, a folder's being the most urgent in it.
    #[must_use]
    pub fn of(&self, path: &OsStr) -> GitState {
        let path = path.as_bytes();
        if path.is_empty() {
            let states = self.paths.iter().map(|entry| entry.1);
            return states.filter(|&state| state != GitState::Ignored).max().unwrap_or_default();
        }
        let slash = path.iter().rposition(|&byte| byte == b'/');
        let (folder, name) = match slash.and_then(|at| path.split_at_checked(at)) {
            Some((folder, name)) => (folder, name.strip_prefix(b"/").unwrap_or(name)),
            None => (&b""[..], path),
        };
        let (names, others) = self.in_folder(OsStr::from_bytes(folder));
        names.iter().find(|entry| entry.0.as_bytes() == name).map_or(others, |entry| entry.1)
    }

    /// `main ↑1 ↓2`, `detached at 1a2b3c4`.
    #[must_use]
    pub fn branch(&self) -> String {
        let mut text = match (&self.head, self.commit) {
            (Some(head), Some(_)) => head.clone(),
            (Some(head), None) => format!("{head} (no commits yet)"),
            (None, Some(commit)) => {
                format!("detached at {}", commit.get(..SHORT_COMMIT).unwrap_or(commit))
            }
            (None, None) => "detached".to_owned(),
        };
        for (arrow, count) in [('↑', self.ahead), ('↓', self.behind)] {
            if count > 0 {
                append(&mut text, format_args!(" {arrow}{count}"));
            }
        }
        text
    }

    /// For a status bar: `main ↑1 · 2 modified · 1 untracked`.
    #[must_use]
    pub fn summary(&self) -> String {
        let mut text = self.branch();
        let conflicts = if self.conflicts == 1 { "conflict" } else { "conflicts" };
        let parts = [
            (self.conflicts, conflicts),
            (self.modified, "modified"),
            (self.staged, "staged"),
            (self.untracked, "untracked"),
        ];
        for (count, what) in parts.iter().filter(|part| part.0 > 0) {
            append(&mut text, format_args!(" · {count} {what}"));
        }
        if parts.iter().all(|part| part.0 == 0) {
            text.push_str(" · clean");
        }
        text
    }
}

fn add(count: &mut u32, one: bool) {
    *count = count.saturating_add(u32::from(one));
}

/// Adds to a text, which can't fail.
fn append(text: &mut String, what: std::fmt::Arguments<'_>) {
    if text.write_fmt(what).is_err() {
        text.push('…');
    }
}

/// What is left of `path` below `folder`; `None` if it isn't in there.
fn below<'a>(path: &'a [u8], folder: &[u8]) -> Option<&'a [u8]> {
    if folder.is_empty() {
        return Some(path);
    }
    path.strip_prefix(folder)?.strip_prefix(b"/").filter(|rest| !rest.is_empty())
}
