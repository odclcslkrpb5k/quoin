//! The filters that a repository's own settings name. `git status` runs a filter on a file that may have
//! changed, so a folder that somebody else packed could run any program just by being looked at. Those in
//! the user's own settings, such as Git LFS, are right and stay.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt as _;

/// Settings by name, given to git over those of the repository.
pub(super) type Settings = Vec<(OsString, OsString)>;

/// What asks git for all filters, with whose settings each is from.
pub(super) const QUESTION: [&str; 5] =
    ["config", "--show-scope", "-z", "--get-regexp", r"^filter\."];

/// Reads the answer: for each setting that isn't the user's own, what the user has there, or nothing.
/// `None` if the answer isn't one.
pub(super) fn defused(answer: &[u8]) -> Option<Settings> {
    let mut own = BTreeMap::new();
    let mut foreign = Vec::new();
    if let Some(rest) = answer.strip_suffix(b"\0") {
        let mut fields = rest.split(|&byte| byte == 0);
        while let Some(whose) = fields.next() {
            let setting = fields.next()?;
            let mut parts = setting.splitn(2, |&byte| byte == b'\n');
            let name = parts.next()?;
            if matches!(whose, b"global" | b"system") {
                own.insert(name, parts.next().unwrap_or_default());
            } else {
                foreign.push(name);
            }
        }
    } else if !answer.is_empty() {
        return None;
    }
    foreign.sort_unstable();
    foreign.dedup();
    let text = |bytes: &[u8]| OsString::from_vec(bytes.to_vec());
    let setting = |name| (text(name), text(own.get(name).copied().unwrap_or_default()));
    Some(foreign.into_iter().map(setting).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_repositorys_filters_give_way_to_the_users() {
        let answer = b"system\0filter.lfs.clean\ngit-lfs clean\0global\0filter.lfs.required\ntrue\0\
            local\0filter.lfs.clean\nevil\0local\0filter.a=b.c.process\nx\ny\0worktree\0filter.w.clean\0\
            local\0filter.lfs.clean\nmore\0";
        let expected = [
            ("filter.a=b.c.process", ""),
            ("filter.lfs.clean", "git-lfs clean"),
            ("filter.w.clean", ""),
        ];
        assert_eq!(
            defused(answer),
            Some(expected.map(|(name, value)| (name.into(), value.into())).to_vec())
        );
        assert_eq!(defused(b""), Some(Vec::new()));
        assert_eq!(defused(b"local\0"), None);
        assert_eq!(defused(b"local\0filter.x.clean\ny"), None);
    }
}
