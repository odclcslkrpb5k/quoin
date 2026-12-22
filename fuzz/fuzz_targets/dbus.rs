//! What comes from the bus: any bytes are read without a panic, and what was read is the same message
//! when it is written and read again.
#![no_main]

use dbus::{Message, Sent};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Sent::Whole(Some(message), length) = Message::decode(data) else { return };
    assert!(length <= data.len());
    let bytes = message.encode();
    // Numbers that aren't any differ from themselves, so the bytes are compared.
    let Sent::Whole(Some(again), length) = Message::decode(&bytes) else {
        panic!("not read again")
    };
    assert_eq!((again.encode(), length), (bytes.clone(), bytes.len()));
});
