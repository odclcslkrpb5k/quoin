//! Where a folder or file is: on this machine, or on another that ssh reaches.
//!
//! Two machines often have the same layout, so a path there that reached the code for files here
//! would be a valid path here, and deleting it would delete the wrong file. Everything above that
//! code has a `Place`; the only way to a `Path` is `as_local`, which has none for another machine.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use base::{Error, check_name, to_shown};

/// The longest ssh destination that is taken, in bytes.
const HOST_MAX: usize = 255;

/// A destination that is safe to give to ssh: it can't be read as an option, such as
/// `-oProxyCommand=...`, which would run a command.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Host(Arc<str>);

impl Host {
    /// None if ssh might read it as something else.
    #[must_use]
    pub fn new(name: &str) -> Option<Self> {
        let fits = |byte: u8| byte.is_ascii_alphanumeric() || b"._@:%+-[]".contains(&byte);
        let is_safe = (1..=HOST_MAX).contains(&name.len())
            && !name.starts_with('-')
            && name.bytes().all(fits);
        is_safe.then(|| Self(name.into()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// `path` with no ".", "..", or slash too many. Only by its text: links aren't followed.
fn tidy(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() || path.as_os_str().as_bytes().contains(&0) {
        return None;
    }
    let mut out = PathBuf::from("/");
    for part in path.components() {
        match part {
            Component::Normal(name) => out.push(name),
            Component::ParentDir => {
                // False at the root, whose parent is itself.
                let _was_inside = out.pop();
            }
            Component::RootDir | Component::CurDir | Component::Prefix(_) => {}
        }
    }
    Some(out)
}

/// A folder or file on some machine. Cheap to clone.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Place {
    host: Option<Host>,
    /// Absolute and tidy.
    path: Arc<Path>,
}

impl Place {
    /// On this machine. None if `path` isn't absolute.
    #[must_use]
    pub fn here(path: &Path) -> Option<Self> {
        Some(Self { host: None, path: tidy(path)?.into() })
    }

    /// On another. None if `path` isn't absolute.
    #[must_use]
    pub fn there(host: &Host, path: &Path) -> Option<Self> {
        Some(Self { host: Some(host.clone()), path: tidy(path)?.into() })
    }

    /// `path` on the same machine, from here if it is relative. None if it can't be a path.
    #[must_use]
    pub fn join(&self, path: &Path) -> Option<Self> {
        Some(Self { host: self.host.clone(), path: tidy(&self.path.join(path))?.into() })
    }

    /// The path for this machine's files, if it is on this machine.
    #[must_use]
    pub fn as_local(&self) -> Option<&Path> {
        self.host.is_none().then_some(&*self.path)
    }

    /// The path on its own machine: to be sent there, or shown. Bytes, which nothing that opens
    /// files takes by mistake.
    #[must_use]
    pub fn path_there(&self) -> &[u8] {
        self.path.as_os_str().as_bytes()
    }

    /// The other machine, or none for this one.
    #[must_use]
    pub fn host(&self) -> Option<&Host> {
        self.host.as_ref()
    }

    #[must_use]
    pub fn is_root(&self) -> bool {
        self.path.parent().is_none()
    }

    /// The folder that it is in; the root's is the root.
    #[must_use]
    pub fn parent(&self) -> Self {
        let path = self.path.parent().unwrap_or(&self.path);
        Self { host: self.host.clone(), path: path.into() }
    }

    /// What is called `name` in this folder.
    ///
    /// # Errors
    /// If it isn't one name.
    pub fn child(&self, name: &OsStr) -> Result<Self, Error> {
        check_name(name)?;
        Ok(Self { host: self.host.clone(), path: self.path.join(name).into() })
    }

    /// The last part, or "/".
    #[must_use]
    pub fn name(&self) -> &OsStr {
        self.path.file_name().unwrap_or(OsStr::new("/"))
    }

    /// The last part, to be shown.
    #[must_use]
    pub fn shown_name(&self) -> String {
        to_shown(self.name().as_bytes())
    }

    fn is_same_machine(&self, other: &Self) -> bool {
        self.host == other.host
    }

    /// Is it `root`, or anywhere in it?
    #[must_use]
    pub fn is_under(&self, root: &Self) -> bool {
        self.is_same_machine(root) && self.path.starts_with(&root.path)
    }

    /// Is it directly in `folder`?
    #[must_use]
    pub fn is_child_of(&self, folder: &Self) -> bool {
        self.is_same_machine(folder) && self.path.parent() == Some(&folder.path)
    }
}

/// As scp takes it: `/path` here, `host:/path` elsewhere.
impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(host) = &self.host {
            write!(f, "{}:", host.as_str())?;
        }
        f.write_str(&to_shown(self.path_there()))
    }
}

/// What a typed path starts from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// Nothing: it is absolute.
    Root,
    /// The home folder.
    Home,
    /// The folder being looked at.
    Current,
}

/// A place as somebody typed it, which may depend on where they are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    /// None: the machine being looked at.
    pub host: Option<Host>,
    pub start: Start,
    pub path: PathBuf,
}

/// Where the ':' after a machine's name is. As scp has it: before any '/', and `[::1]:` for an
/// address with colons in it. A name here with a colon is typed as "./a:b".
fn machine_ends_at(text: &[u8]) -> Option<usize> {
    let is = |wanted: u8| move |byte: &u8| *byte == wanted;
    match text.first()? {
        b'/' | b'.' | b'~' => None,
        b'[' => {
            let colon = text.iter().position(is(b']'))?.checked_add(1)?;
            (text.get(colon) == Some(&b':')).then_some(colon)
        }
        _ => {
            let colon = text.iter().position(is(b':'))?;
            text.iter().position(is(b'/')).is_none_or(|slash| slash > colon).then_some(colon)
        }
    }
}

impl Address {
    /// None if there is nothing, or a machine's name that isn't safe.
    #[must_use]
    pub fn parse(text: &OsStr) -> Option<Self> {
        let text = text.as_bytes();
        if text.is_empty() {
            return None;
        }
        let (host, path) = match machine_ends_at(text).and_then(|at| text.split_at_checked(at)) {
            Some((name, path)) => {
                (Some(Host::new(str::from_utf8(name).ok()?)?), path.strip_prefix(b":")?)
            }
            None => (None, text),
        };
        let (start, path) = match path {
            [b'/', ..] => (Start::Root, path),
            b"~" => (Start::Home, &b""[..]),
            [b'~', b'/', rest @ ..] => (Start::Home, rest),
            // On another machine nobody is in a folder yet.
            _ if host.is_some() => (Start::Home, path),
            _ => (Start::Current, path),
        };
        Some(Self { host, start, path: OsString::from_vec(path.to_vec()).into() })
    }
}
