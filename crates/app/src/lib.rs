//! Quoin's windows: the only crate that knows the toolkit. What is shown and what follows from a key
//! or a click is worked out elsewhere (`view`, `logic`); what takes time happens on other threads
//! (`client`, `desktop`), and comes back as a [`Message`].

mod apps;
mod choosing;
mod documents;
mod dragging;
mod drives;
mod editing;
mod files;
mod history;
mod icons;
mod jobs;
mod look;
mod menu;
mod message;
mod naming;
mod pasting;
mod path_bar;
mod properties;
mod quoin;
mod shortcuts;
mod sorry;
mod status;
mod status_line;
mod tab_moves;
mod underway;
mod window;
mod words;

pub use apps::AppReader;
pub use documents::{After, At, Guest, Then};
pub use drives::{DriveAct, Drives};
pub use files::{Clock, Files};
pub use icons::Icons;
pub use jobs::Work;
pub use message::{Act, Asked, Chosen, DocumentDid, Happened, Message, News, PathDid, TabDid};
pub use path_bar::PathBar;
pub use properties::{Known, SeenProperties};
pub use quoin::{Quoin, Seen, Setup};
pub use shortcuts::{Command, shortcut};
pub use sorry::Sorry;
pub use status_line::StatusLine;
pub use tab_moves::Pulled;
pub use underway::{JobId, Underway};
