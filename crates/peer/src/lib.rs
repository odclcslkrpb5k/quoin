//! What a Quoin does with another one, whichever way the bytes go between them: asking for its files
//! ([`Asker`]), answering for one's own ([`Files`]), and running its jobs ([`Jobs`]).
//!
//! One thread reads what comes and hands it over here, and writes what the [`Outbox`] has. It never
//! waits for anything else, so two sides that talk at once can't wait for each other. All the work
//! is on other threads, one for each request, so a hung disk holds up only what needs it.

mod asker;
mod files;
mod jobs;
mod outbox;

pub use asker::Asker;
pub use files::Files;
pub use jobs::Jobs;
pub use outbox::Outbox;
