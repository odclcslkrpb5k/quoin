//! The window's side of other machines, end to end: with the real quoin-serve, and a stand-in for ssh (sshd.rs: the real one).

#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::arithmetic_side_effects,
    reason = "a test's own helpers may fail the test"
)]

mod common;
mod connections;
mod edits;
mod jobs;
mod live;
mod sshd;
