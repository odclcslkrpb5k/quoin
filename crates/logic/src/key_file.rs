//! Files of `[Group]`s and `Key=value` lines, as the desktop has them: Quoin's configuration, and
//! `.desktop` files.

use std::collections::HashMap;
use std::fmt;

/// Values by name, in the order they came. Finding one takes the same time however many there are.
#[derive(Clone, Debug)]
struct Named<V> {
    all: Vec<(String, V)>,
    places: HashMap<String, usize>,
}

impl<V> Default for Named<V> {
    fn default() -> Self {
        Self { all: Vec::new(), places: HashMap::new() }
    }
}

impl<V> Named<V> {
    fn get(&self, name: &str) -> Option<&V> {
        self.all.get(*self.places.get(name)?).map(|(_, value)| value)
    }

    fn get_mut(&mut self, name: &str) -> Option<&mut V> {
        self.all.get_mut(*self.places.get(name)?).map(|(_, value)| value)
    }

    fn set(&mut self, name: &str, value: V) {
        if let Some(old) = self.get_mut(name) {
            *old = value;
        } else {
            self.places.insert(name.to_owned(), self.all.len());
            self.all.push((name.to_owned(), value));
        }
    }

    fn remove(&mut self, name: &str) {
        self.all.retain(|(known, _)| known != name);
        let places = self.all.iter().enumerate();
        self.places = places.map(|(at, (name, _))| (name.clone(), at)).collect();
    }

    fn names(&self) -> impl Iterator<Item = &str> {
        self.all.iter().map(|(name, _)| name.as_str())
    }
}

/// A file's groups and keys in their order, with their values as written. Comments aren't kept.
#[derive(Clone, Debug, Default)]
pub struct KeyFile {
    groups: Named<Named<String>>,
}

/// Is it a key, perhaps with a language: `Name[de]`?
fn is_key(key: &str) -> bool {
    let (name, language) = match key.split_once('[') {
        Some((name, rest)) => (name, rest.strip_suffix(']')),
        None => (key, Some("en")),
    };
    let fits = |letter: char| letter.is_alphanumeric() || "-_.@".contains(letter);
    !name.is_empty()
        && !name.contains(']')
        && !name.ends_with(' ')
        && language.is_some_and(|language| language.chars().all(fits))
}

fn is_group(name: &str) -> bool {
    !name.is_empty() && !name.contains(|letter: char| letter == '[' || letter.is_ascii_control())
}

/// Where a value's list is split, if it is one.
type Separator = Option<char>;

/// The parts of a value, its escapes resolved. A list may end with a separator or not.
fn parts(raw: &str, separator: Separator) -> Result<Vec<String>, String> {
    let mut all = Vec::new();
    let mut part = String::new();
    let mut letters = raw.chars();
    while let Some(letter) = letters.next() {
        if Some(letter) == separator {
            all.push(std::mem::take(&mut part));
            continue;
        }
        if letter != '\\' {
            part.push(letter);
            continue;
        }
        part.push(match letters.next() {
            Some('s') => ' ',
            Some('n') => '\n',
            Some('t') => '\t',
            Some('r') => '\r',
            Some('\\') => '\\',
            Some(other) if Some(other) == separator => other,
            Some(other) => return Err(format!("invalid escape \"\\{other}\"")),
            None => return Err("ends with a \"\\\"".to_owned()),
        });
    }
    if separator.is_none() || !part.is_empty() {
        all.push(part);
    }
    Ok(all)
}

/// A value as it is written. A space is escaped where reading would skip it.
fn escaped(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut is_leading = true;
    for letter in value.chars() {
        is_leading &= letter == ' ' || letter == '\t';
        match letter {
            ' ' if is_leading => out.push_str("\\s"),
            '\t' if is_leading => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\\' => out.push_str("\\\\"),
            _ => out.push(letter),
        }
    }
    out
}

impl KeyFile {
    /// Reads a file. Of a key that is there twice the last counts, and a group's parts are one.
    /// Keys for a language are kept by their whole name.
    ///
    /// # Errors
    /// Names the first line that is none of these.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut file = Self::default();
        let mut current = None;
        for line in text.split('\n') {
            let line = line.strip_suffix('\r').unwrap_or(line);
            let line = line.trim_start_matches(|letter: char| letter.is_ascii_whitespace());
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((name, after)) =
                line.strip_prefix('[').and_then(|rest| rest.split_once(']'))
                && after.trim_ascii().is_empty()
            {
                if !is_group(name) {
                    return Err(format!("invalid group name: {name}"));
                }
                if file.groups.get(name).is_none() {
                    file.groups.set(name, Named::default());
                }
                current = Some(name);
                continue;
            }
            let Some((key, value)) = line.split_once('=').filter(|(key, _)| !key.is_empty()) else {
                return Err(format!("not a [Group], a Key=value or a # comment: {line}"));
            };
            let key = key.trim_ascii_end();
            if !is_key(key) {
                return Err(format!("invalid key name: {key}"));
            }
            let Some(keys) = current.and_then(|group| file.groups.get_mut(group)) else {
                return Err("it doesn't start with a [Group]".to_owned());
            };
            keys.set(key, value.trim_ascii_start().to_owned());
        }
        Ok(file)
    }

    pub fn groups(&self) -> impl Iterator<Item = &str> {
        self.groups.names()
    }

    /// The names of a group's keys.
    pub fn keys(&self, group: &str) -> impl Iterator<Item = &str> {
        self.groups.get(group).into_iter().flat_map(Named::names)
    }

    fn raw(&self, group: &str, key: &str) -> Option<&str> {
        self.groups.get(group)?.get(key).map(String::as_str)
    }

    /// A value, if it is there.
    ///
    /// # Errors
    /// If it has an escape that means nothing.
    #[must_use]
    pub fn text(&self, group: &str, key: &str) -> Option<Result<String, String>> {
        self.raw(group, key).map(|raw| parts(raw, None).map(|parts| parts.concat()))
    }

    /// The parts of a value between ';', if it is there. An escaped one, `\;`, is in a part.
    ///
    /// # Errors
    /// If it has an escape that means nothing.
    #[must_use]
    pub fn list(&self, group: &str, key: &str) -> Option<Result<Vec<String>, String>> {
        self.raw(group, key).map(|raw| parts(raw, Some(';')))
    }

    /// Puts a value in. Both names are the program's own: they have nothing in them that ends them.
    pub fn set(&mut self, group: &str, key: &str, value: &str) {
        let value = escaped(value);
        if let Some(keys) = self.groups.get_mut(group) {
            keys.set(key, value);
        } else {
            let mut keys = Named::default();
            keys.set(key, value);
            self.groups.set(group, keys);
        }
    }

    pub(crate) fn remove(&mut self, group: &str, key: &str) {
        if let Some(keys) = self.groups.get_mut(group) {
            keys.remove(key);
        }
    }
}

/// The file's text.
impl fmt::Display for KeyFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (at, (group, keys)) in self.groups.all.iter().enumerate() {
            writeln!(f, "{}[{group}]", if at == 0 { "" } else { "\n" })?;
            for (key, value) in &keys.all {
                writeln!(f, "{key}={value}")?;
            }
        }
        Ok(())
    }
}
