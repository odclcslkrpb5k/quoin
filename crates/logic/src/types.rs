//! What type a file has, by its name alone: nobody reads the file for it.
//!
//! - Only the database's `*.ext` patterns count, not those for whole names.
//! - A dot at the start begins no extension: ".bashrc" has none.
//! - The longest extension wins: "a.tar.gz" is a "tar.gz".
//! - Case doesn't matter, except for patterns that say so (`*.C`), which win at the same weight.
//! - For one extension the greatest weight wins, and of equals the first.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt as _;

use base::EntryKind;

/// The longest extension that is looked for, in bytes.
pub const EXTENSION_MAX: usize = 64;
/// The greatest weight that a pattern has.
const WEIGHT_MAX: u16 = 1000;
/// The longest name of a type or an icon, in bytes.
const TYPE_MAX: usize = 255;

/// Types that aren't found by an extension, with their icons. Their places here are their ids.
const BUILT_IN: [(&str, &str); 8] = [
    ("application/octet-stream", "text-x-generic"),
    ("inode/directory", "folder"),
    ("application/x-executable", "application-x-executable"),
    ("inode/symlink", "text-x-generic"),
    ("inode/chardevice", "text-x-generic"),
    ("inode/blockdevice", "text-x-generic"),
    ("inode/fifo", "text-x-generic"),
    ("inode/socket", "text-x-generic"),
];

/// A type in the table that gave it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TypeId(u16);

impl TypeId {
    /// Nothing is known of it.
    pub const UNKNOWN: Self = Self(0);
    pub const FOLDER: Self = Self(1);
    /// A file that may be run, with no extension that says more.
    pub const EXECUTABLE: Self = Self(2);
    pub const BROKEN_LINK: Self = Self(3);
    pub const CHARACTER_DEVICE: Self = Self(4);
    pub const BLOCK_DEVICE: Self = Self(5);
    pub const PIPE: Self = Self(6);
    pub const SOCKET: Self = Self(7);
}

#[derive(Clone, Debug)]
struct Type {
    name: String,
    icon: String,
    generic_icon: String,
}

#[derive(Clone, Copy, Debug)]
struct Mapping {
    id: TypeId,
    weight: u16,
}

type Extensions = HashMap<Box<[u8]>, Mapping>;

/// Types being collected.
#[derive(Clone, Debug)]
pub struct TypeTableBuilder {
    names: Vec<String>,
    ids: HashMap<String, TypeId>,
    any_case: Extensions,
    exact_case: Extensions,
    generic_icons: HashMap<String, String>,
}

/// Every type that is known, and the extensions that lead to them.
#[derive(Clone, Debug)]
pub struct TypeTable {
    types: Vec<Type>,
    any_case: Extensions,
    exact_case: Extensions,
    /// The longest extension in it.
    longest: usize,
}

fn is_extension(extension: &[u8]) -> bool {
    let fits = |&byte: &u8| byte > b' ' && byte != 0x7f && !b"/*?[\\".contains(&byte);
    (1..=EXTENSION_MAX).contains(&extension.len()) && extension.iter().all(fits)
}

/// Is it "type/subtype", of the characters that RFC 6838 allows?
fn is_type(name: &str) -> bool {
    let fits = |byte: u8| byte.is_ascii_alphanumeric() || b"!#$&^_.+-".contains(&byte);
    name.len() <= TYPE_MAX
        && name.split_once('/').is_some_and(|(kind, rest)| {
            !kind.is_empty() && !rest.is_empty() && kind.bytes().chain(rest.bytes()).all(fits)
        })
}

/// As the freedesktop specification has it for a type with no icon of its own.
fn usual_generic_icon(name: &str) -> String {
    match name.split_once('/') {
        Some((kind @ ("text" | "image" | "audio" | "video" | "font"), _)) => {
            format!("{kind}-x-generic")
        }
        Some(_) | None => "application-x-generic".to_owned(),
    }
}

/// Up to a NUL, if there is one.
fn before_nul(line: &[u8]) -> &[u8] {
    line.split(|&byte| byte == 0).next().unwrap_or_default()
}

impl Default for TypeTableBuilder {
    fn default() -> Self {
        let mut builder = Self {
            names: Vec::new(),
            ids: HashMap::new(),
            any_case: HashMap::new(),
            exact_case: HashMap::new(),
            generic_icons: HashMap::new(),
        };
        for (name, icon) in BUILT_IN {
            // There is room: the table is empty.
            let _id = builder.id_of(name);
            builder.generic_icons.insert(name.to_owned(), icon.to_owned());
        }
        builder
    }
}

impl TypeTableBuilder {
    /// With the built-in types alone.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// None if there are too many types.
    fn id_of(&mut self, name: &str) -> Option<TypeId> {
        if let Some(&id) = self.ids.get(name) {
            return Some(id);
        }
        let id = u16::try_from(self.names.len()).ok().filter(|&id| id < u16::MAX).map(TypeId)?;
        self.names.push(name.to_owned());
        self.ids.insert(name.to_owned(), id);
        Some(id)
    }

    /// Files ending in `.extension` have the type `name`. False, and nothing changes, if either
    /// is malformed.
    pub fn add(&mut self, extension: &[u8], name: &str, weight: u16, is_exact_case: bool) -> bool {
        if !is_extension(extension) || !is_type(name) {
            return false;
        }
        let Some(id) = self.id_of(name) else { return false };
        let mapping = Mapping { id, weight: weight.min(WEIGHT_MAX) };
        let (table, key) = if is_exact_case {
            (&mut self.exact_case, extension.to_vec())
        } else {
            (&mut self.any_case, extension.to_ascii_lowercase())
        };
        let known = table.entry(key.into()).or_insert(mapping);
        if known.weight < mapping.weight {
            *known = mapping;
        }
        true
    }

    /// Adds the patterns of a shared-mime-info `globs2` file, and says how many.
    pub fn add_globs(&mut self, data: &[u8]) -> usize {
        data.split(|&byte| byte == b'\n').filter(|line| self.add_glob(before_nul(line))).count()
    }

    /// `weight:type:*.ext`, perhaps with `:flags`. False if it is anything else.
    fn add_glob(&mut self, line: &[u8]) -> bool {
        let fields: Vec<&[u8]> = line.split(|&byte| byte == b':').collect();
        let (weight, name, glob, flags) = match *fields.as_slice() {
            [weight, name, glob] => (weight, name, glob, &b""[..]),
            [weight, name, glob, flags] => (weight, name, glob, flags),
            _ => return false,
        };
        let weight = str::from_utf8(weight)
            .ok()
            .filter(|text| text.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|text| text.parse().ok())
            .filter(|&weight| weight <= WEIGHT_MAX);
        let (Some(weight), Ok(name), Some(extension)) =
            (weight, str::from_utf8(name), glob.strip_prefix(b"*."))
        else {
            return false;
        };
        let is_exact_case = flags.split(|&byte| byte == b',').any(|flag| flag == b"cs");
        self.add(extension, name, weight, is_exact_case)
    }

    /// Adds a shared-mime-info `generic-icons` file: `type:icon` lines, of which the last wins.
    pub fn add_generic_icons(&mut self, data: &[u8]) {
        for line in data.split(|&byte| byte == b'\n') {
            let Some((name, icon)) =
                str::from_utf8(before_nul(line)).ok().and_then(|line| line.split_once(':'))
            else {
                continue;
            };
            let is_icon = (1..=TYPE_MAX).contains(&icon.len()) && !icon.contains('/');
            let is_built_in = BUILT_IN.iter().any(|(built_in, _)| *built_in == name);
            if is_icon && is_type(name) && !is_built_in {
                self.generic_icons.insert(name.to_owned(), icon.to_owned());
            }
        }
    }

    #[must_use]
    pub fn finish(mut self) -> TypeTable {
        let icons = &mut self.generic_icons;
        let types = self
            .names
            .into_iter()
            .map(|name| Type {
                icon: name.replace('/', "-"),
                generic_icon: icons.remove(&name).unwrap_or_else(|| usual_generic_icon(&name)),
                name,
            })
            .collect();
        let longest = self.any_case.keys().chain(self.exact_case.keys()).map(|key| key.len()).max();
        TypeTable {
            types,
            any_case: self.any_case,
            exact_case: self.exact_case,
            longest: longest.unwrap_or(0),
        }
    }
}

impl TypeTable {
    /// The type of a file by its extension alone.
    fn by_extension(&self, extension: &[u8]) -> Option<TypeId> {
        // On the stack, as this is done for every file in a folder.
        let mut lower = [0_u8; EXTENSION_MAX];
        let lower = lower.get_mut(..extension.len())?;
        lower.copy_from_slice(extension);
        lower.make_ascii_lowercase();
        let exact = self.exact_case.get(extension);
        let any = self.any_case.get(&*lower);
        match (exact, any) {
            (Some(exact), Some(any)) if exact.weight < any.weight => Some(any.id),
            (Some(found), _) | (None, Some(found)) => Some(found.id),
            (None, None) => None,
        }
    }

    /// The type of what is called `name`.
    #[must_use]
    pub fn of(&self, name: &OsStr, kind: EntryKind, is_executable: bool) -> TypeId {
        match kind {
            EntryKind::File => {}
            EntryKind::Folder => return TypeId::FOLDER,
            EntryKind::CharDevice => return TypeId::CHARACTER_DEVICE,
            EntryKind::BlockDevice => return TypeId::BLOCK_DEVICE,
            EntryKind::Pipe => return TypeId::PIPE,
            EntryKind::Socket => return TypeId::SOCKET,
            EntryKind::BrokenLink => return TypeId::BROKEN_LINK,
        }
        // From the longest to the shortest. The first byte is never the dot of one.
        let mut rest = name.as_bytes().get(1..).unwrap_or_default();
        while let Some(dot) = rest.iter().position(|&byte| byte == b'.') {
            rest = rest.split_at_checked(dot).and_then(|(_, at)| at.get(1..)).unwrap_or_default();
            if (1..=self.longest).contains(&rest.len())
                && let Some(id) = self.by_extension(rest)
            {
                return id;
            }
        }
        if is_executable { TypeId::EXECUTABLE } else { TypeId::UNKNOWN }
    }

    fn get(&self, id: TypeId) -> Option<&Type> {
        self.types.get(usize::from(id.0))
    }

    /// Its name, such as "image/png".
    #[must_use]
    pub fn name(&self, id: TypeId) -> &str {
        self.get(id).map_or("application/octet-stream", |found| &found.name)
    }

    /// Its own icon's name, such as "image-png".
    #[must_use]
    pub fn icon(&self, id: TypeId) -> &str {
        self.get(id).map_or("application-octet-stream", |found| &found.icon)
    }

    /// The icon for its kind, if there is none of its own: "image-x-generic".
    #[must_use]
    pub fn generic_icon(&self, id: TypeId) -> &str {
        self.get(id).map_or("text-x-generic", |found| &found.generic_icon)
    }
}
