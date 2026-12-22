//! Finding a row by its name, without keeping every name twice.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::ffi::{OsStr, OsString};
use std::hash::{BuildHasher, RandomState};

/// Where the row of each name is. It has only the names' hashes; whoever asks has the rows, and
/// says which name is at a place.
#[derive(Clone, Debug, Default)]
pub(crate) struct Names<S = RandomState> {
    hasher: S,
    by_hash: HashMap<u64, u32>,
    /// Names whose hash another one had when they came: all but never any.
    others: HashMap<OsString, u32>,
}

impl<S: BuildHasher> Names<S> {
    /// The place of `name`, if it is there.
    pub(crate) fn get(&self, name: &OsStr, is_at: impl Fn(u32) -> bool) -> Option<u32> {
        let hash = self.hasher.hash_one(name);
        let found = self.by_hash.get(&hash).copied().filter(|&place| is_at(place));
        found.or_else(|| self.others.get(name).copied())
    }

    /// Adds a name that isn't there.
    pub(crate) fn add(&mut self, name: &OsStr, place: u32) {
        let hash = self.hasher.hash_one(name);
        match self.by_hash.entry(hash) {
            Entry::Vacant(entry) => {
                entry.insert(place);
            }
            Entry::Occupied(_) => {
                self.others.insert(name.to_owned(), place);
            }
        }
    }

    /// Takes the name out that is at `place`.
    pub(crate) fn remove(&mut self, name: &OsStr, place: u32) {
        let hash = self.hasher.hash_one(name);
        if self.by_hash.get(&hash) == Some(&place) {
            self.by_hash.remove(&hash);
        } else {
            self.others.remove(name);
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.by_hash.len().saturating_add(self.others.len())
    }
}

#[cfg(test)]
mod tests {
    use std::hash::{BuildHasherDefault, Hasher};

    use super::*;

    /// Every name has the same hash.
    #[derive(Default)]
    struct Same;

    impl Hasher for Same {
        fn finish(&self) -> u64 {
            7
        }

        fn write(&mut self, _: &[u8]) {}
    }

    #[test]
    fn names_with_one_hash_are_told_apart() {
        let all: Vec<_> = ["a", "b", "c"].map(OsStr::new).into();
        let mut names = Names::<BuildHasherDefault<Same>>::default();
        for (name, place) in all.iter().zip(0..) {
            names.add(name, place);
        }
        let find = |names: &Names<_>, name: &str| {
            let is_at = |place| all.iter().zip(0..).any(|(n, at)| at == place && *n == name);
            names.get(OsStr::new(name), is_at)
        };
        assert_eq!(
            ["a", "b", "c", "d"].map(|n| find(&names, n)),
            [Some(0), Some(1), Some(2), None]
        );
        // The first has the hash's own place; the others stay when it goes, and it can come back.
        names.remove(OsStr::new("a"), 0);
        assert_eq!(["a", "b", "c"].map(|n| find(&names, n)), [None, Some(1), Some(2)]);
        names.add(OsStr::new("a"), 0);
        names.remove(OsStr::new("b"), 1);
        assert_eq!(["a", "b", "c"].map(|n| find(&names, n)), [Some(0), None, Some(2)]);
        assert_eq!(names.len(), 2);
    }
}
