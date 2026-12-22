//! Quoin's windows: the only crate that knows the toolkit. What is shown and what follows from a key
//! or a click is worked out elsewhere (`view`, `logic`); what takes time happens on other threads
//! (`client`, `desktop`), and comes back as a [`Message`].

mod files;
mod history;
mod icons;
mod look;
mod menu;
mod message;
mod quoin;
mod shortcuts;
mod status;
mod window;

pub use files::{Clock, Files};
pub use icons::Icons;
pub use message::{Act, Chosen, Happened, Message, News};
pub use quoin::{Quoin, Seen, Setup};
pub use shortcuts::{Command, shortcut};
