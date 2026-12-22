//! What a Quoin does with another one, whichever way the bytes go between them: asking for its files
//! ([`Asker`]), answering for one's own ([`Files`]), and running its jobs ([`Jobs`]).
//!
//! One thread reads what comes and hands it over here, and writes what the [`Outbox`] has. It never
//! waits for anything else, so two sides that talk at once can't wait for each other. All the work
//! is on other threads, one for each request, so a hung disk holds up only what needs it.

mod asker;
mod files;
mod jobs;
mod machine;
mod outbox;

pub use asker::{Asked, Asker, Made, Session, Use};
pub use files::{Files, Shared, info};
pub use jobs::Jobs;
pub use machine::machine_id;
pub use outbox::Outbox;
