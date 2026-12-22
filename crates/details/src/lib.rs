//! What Properties shows of a file, as data: sections of fields with typed values. Whoever knows
//! something of a kind of file adds sections; the window lays them out, and each kind of value is
//! written in one way, whoever it came from. Pure: the clock on the wall is an argument.

mod general;
mod permissions;
mod value;

pub use general::general;
pub use permissions::{Class, Permissions, Right};
pub use value::{Value, size_text};

/// Where a section is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// With what every file has.
    General,
    /// On a page of its own.
    Own,
}

/// Fields that belong together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub page: Page,
    /// The name of its page, or its heading on the general one. Empty: none.
    pub title: String,
    pub fields: Vec<Field>,
}

/// One line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    /// What it is, such as "Size".
    pub label: &'static str,
    pub value: Value,
}

impl Section {
    /// The value of the field with this label.
    #[must_use]
    pub fn get(&self, label: &str) -> Option<&Value> {
        self.fields.iter().find(|field| field.label == label).map(|field| &field.value)
    }
}
