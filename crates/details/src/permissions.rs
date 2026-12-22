//! Who may do what with a file.

use base::Info;

use crate::value::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Owner,
    Group,
    Others,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Right {
    Read,
    Write,
    Execute,
}

/// The permissions of a file, as the user sets them before they are applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Permissions {
    /// Nine bits, as chmod has them.
    bits: u32,
    before: u32,
    /// Why they can't be changed; none if they can.
    pub locked: Option<String>,
}

fn bit(class: Class, right: Right) -> u32 {
    let right = match right {
        Right::Read => 4,
        Right::Write => 2,
        Right::Execute => 1,
    };
    match class {
        Class::Owner => right << 6,
        Class::Group => right << 3,
        Class::Others => right,
    }
}

impl Permissions {
    /// Those of a file. `me` is who the user is where the file is, if that is known: only the owner
    /// and root may change them.
    #[must_use]
    pub fn of(info: &Info, me: Option<u32>) -> Self {
        let bits = info.mode & 0o777;
        let locked = if info.dangling {
            Some("A broken link has no permissions.".to_owned())
        } else if me.is_some_and(|me| me == 0 || me == info.uid) {
            None
        } else {
            let owner = Value::Account { name: info.owner.clone(), id: info.uid };
            Some(format!("Only {} can change these.", owner.shown(&|_| None)))
        };
        Self { bits, before: bits, locked }
    }

    #[must_use]
    pub fn has(&self, class: Class, right: Right) -> bool {
        self.bits & bit(class, right) != 0
    }

    pub fn set(&mut self, class: Class, right: Right, is_allowed: bool) {
        let bit = bit(class, right);
        self.bits = if is_allowed { self.bits | bit } else { self.bits & !bit };
    }

    /// The nine bits.
    #[must_use]
    pub fn bits(&self) -> u32 {
        self.bits
    }

    /// Such as "644".
    #[must_use]
    pub fn octal(&self) -> String {
        format!("{:03o}", self.bits)
    }

    /// Is there anything to apply?
    #[must_use]
    pub fn is_changed(&self) -> bool {
        self.locked.is_none() && self.bits != self.before
    }
}
