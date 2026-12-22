//! D-Bus: asking other programs of the system, such as the one for drives, and hearing what they tell.
//! Only what Quoin needs of it: calls, their answers and signals. No file descriptors, no services.
//!
//! What comes from the bus is read with limits on size, depth and count ([`Message::decode`]); it never
//! panics, whatever was sent (the fuzz target `dbus`).

mod bus;
mod message;
mod value;

pub use bus::{Bus, Call, Refused, socket_path};
pub use message::{MESSAGE_MAX, Message, MessageKind, Sent};
pub use value::{Type, Value};
