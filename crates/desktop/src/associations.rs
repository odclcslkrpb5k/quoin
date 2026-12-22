//! `mimeapps.list`: which applications the user and the system chose for a type. Reading it, and
//! changing one choice in it without touching anything else, comments included.

use std::collections::HashMap;

use logic::KeyFile;

/// The groups of a `mimeapps.list`.
const DEFAULTS: &str = "Default Applications";
const ADDED: &str = "Added Associations";
const REMOVED: &str = "Removed Associations";
/// The only group of a `mimeinfo.cache`.
const COLLECTED: &str = "MIME Cache";

/// Applications by type, each list in the order in which they count.
pub(crate) type ByType = HashMap<String, Vec<String>>;

/// Which file it is, and so what counts in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum List {
    /// For one desktop, or an old one: only defaults.
    Defaults,
    /// `mimeapps.list` itself.
    All,
    /// `mimeinfo.cache`: what the folder's applications say that they open. In GIO that is one more
    /// list of what was added, so what the folder itself removed is left out.
    Collected,
}

/// What the lists of one folder say.
#[derive(Debug, Default)]
pub(crate) struct Choices {
    pub(crate) defaults: ByType,
    pub(crate) added: ByType,
    pub(crate) removed: ByType,
}

/// Adds to a type's list what isn't in it, nor in `but`. The first list is taken as it is.
fn extend(all: &mut ByType, name: String, more: Vec<String>, but: Option<&Vec<String>>) {
    let Some(known) = all.get_mut(&name) else {
        all.insert(name, more);
        return;
    };
    for id in more {
        if !known.contains(&id) && but.is_none_or(|but| !but.contains(&id)) {
            known.push(id);
        }
    }
}

impl Choices {
    /// Adds what a file says. What is there already counts more. `real` gives a type its real name.
    pub(crate) fn add(&mut self, text: &str, list: List, real: &dyn Fn(&str) -> String) {
        let Ok(file) = KeyFile::parse(text) else { return };
        let file = &file;
        let lists = |group: &'static str| {
            let keys = file.keys(group);
            keys.filter_map(move |key| Some((real(key), file.list(group, key)?.ok()?)))
        };
        let added = match list {
            List::Defaults => None,
            List::All => Some(ADDED),
            List::Collected => Some(COLLECTED),
        };
        if let Some(added) = added {
            for (name, ids) in lists(added) {
                let but = self.removed.get(&name);
                extend(&mut self.added, name, ids, but);
            }
            for (name, ids) in lists(REMOVED) {
                let but = self.added.get(&name);
                extend(&mut self.removed, name, ids, but);
            }
        }
        for (name, ids) in lists(DEFAULTS) {
            extend(&mut self.defaults, name, ids, None);
        }
    }
}

/// The lines of a file, to be changed.
struct Lines(Vec<String>);

impl Lines {
    /// Where the group's own lines are.
    fn group(&self, group: &str) -> Option<std::ops::Range<usize>> {
        let is_head = |line: &String| line.trim_ascii().starts_with('[');
        let head = format!("[{group}]");
        let start = self.0.iter().position(|line| line.trim_ascii() == head)?.saturating_add(1);
        let length = self.0.iter().skip(start).position(is_head);
        Some(start..length.map_or(self.0.len(), |length| start.saturating_add(length)))
    }

    /// Changes the applications that the group has for the type.
    fn change(&mut self, group: &str, name: &str, change: &dyn Fn(Vec<String>) -> Vec<String>) {
        let found = self.group(group);
        let lines = found.clone().and_then(|range| self.0.get_mut(range)).unwrap_or_default();
        let key = |line: &&mut String| {
            line.split_once('=').is_some_and(|(key, _)| key.trim_ascii() == name)
        };
        // Of a key that is there twice, the last counts.
        let line = lines.iter_mut().rfind(key);
        let old = line.as_ref().and_then(|line| line.split_once('=')).map(|(_, value)| {
            let ids = value.split(';').map(str::trim_ascii).filter(|id| !id.is_empty());
            ids.map(str::to_owned).collect()
        });
        let is_new = old.is_none();
        let new = change(old.unwrap_or_default());
        if new.is_empty() && is_new {
            return;
        }
        let new = format!("{name}={};", new.join(";"));
        match (line, found) {
            (Some(line), _) => *line = new,
            (None, Some(range)) => {
                // After the last line that says something.
                let own = self.0.get(range.clone()).unwrap_or_default();
                let last = own.iter().rposition(|line| !line.trim_ascii().is_empty());
                let after = last.map_or(0, |last| last.saturating_add(1));
                self.0.insert(range.start.saturating_add(after), new);
            }
            (None, None) => {
                if self.0.last().is_some_and(|line| !line.is_empty()) {
                    self.0.push(String::new());
                }
                self.0.extend([format!("[{group}]"), new]);
            }
        }
    }
}

/// `text`, the user's `mimeapps.list`, with the application `id` first of those for the type
/// `name`, and as the one that opens it if `is_default`.
pub(crate) fn choose(text: &str, name: &str, id: &str, is_default: bool) -> String {
    let mut lines = Lines(text.lines().map(str::to_owned).collect());
    if is_default {
        lines.change(DEFAULTS, name, &|_old| vec![id.to_owned()]);
    }
    let without = |ids: Vec<String>| ids.into_iter().filter(|old| old != id).collect::<Vec<_>>();
    lines.change(REMOVED, name, &without);
    lines.change(ADDED, name, &|old| {
        let mut new = vec![id.to_owned()];
        new.extend(without(old));
        new
    });
    lines.0.push(String::new());
    lines.0.join("\n")
}

#[cfg(test)]
mod tests {
    use super::{Choices, List, choose};

    #[test]
    fn a_choice_leaves_everything_else_as_it_was() {
        let old = "# mine\n[Default Applications]\ntext/plain=a.desktop\n# end\n\n\
                   [Removed Associations]\ntext/plain=b.desktop;c.desktop;\n";
        let new = choose(old, "text/plain", "b.desktop", true);
        assert_eq!(
            new,
            "# mine\n[Default Applications]\ntext/plain=b.desktop;\n# end\n\n\
             [Removed Associations]\ntext/plain=c.desktop;\n\n\
             [Added Associations]\ntext/plain=b.desktop;\n"
        );
        let again = choose(&new, "image/png", "d.desktop", false);
        assert!(again.ends_with("text/plain=b.desktop;\nimage/png=d.desktop;\n"), "{again}");
        assert!(!again.contains("image/png=d.desktop;\n# end"), "it isn't the default");
        assert_eq!(choose("", "a/b", "x.desktop", false), "[Added Associations]\na/b=x.desktop;\n");
    }

    #[test]
    fn what_was_read_first_counts() {
        let mut choices = Choices::default();
        let real = |name: &str| name.replace("old", "new");
        let first = "[Default Applications]\na/old=1;2\n[Added Associations]\na/b=9\n";
        choices.add(first, List::Defaults, &real);
        let second = "[Default Applications]\na/new=2;3\n[Added Associations]\na/b=4;5\n\
                      [Removed Associations]\na/b=6\n";
        choices.add(second, List::All, &real);
        choices.add("[MIME Cache]\na/b=6;5;7\n", List::Collected, &real);
        assert_eq!(choices.defaults["a/new"], ["1", "2", "3"]);
        assert_eq!(choices.added["a/b"], ["4", "5", "7"]);
        assert_eq!(choices.removed["a/b"], ["6"]);
    }
}
