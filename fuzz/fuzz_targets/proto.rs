//! What another machine sends: any answer will do but a panic. What is understood can be said again,
//! and means the same from then on. (Not at once: a text that isn't UTF-8 becomes longer, and is cut.)
#![no_main]

use libfuzzer_sys::fuzz_target;
use proto::{Message, decode, encode, next_frame, read_greeting};

fn said_again(channel: u64, message: &Message) -> Message {
    let mut out = Vec::new();
    encode(&mut out, channel, message).expect("what came can be sent");
    let frame = next_frame(&out).expect("a frame").expect("all of it");
    assert_eq!((frame.size, frame.channel), (out.len(), channel));
    decode(&frame).expect("what was sent is understood")
}

fuzz_target!(|data: &[u8]| {
    let _greeting = read_greeting(data);
    let mut left = data;
    while let Ok(Some(frame)) = next_frame(left) {
        if let Ok(message) = decode(&frame) {
            let once = said_again(frame.channel, &message);
            assert_eq!(said_again(frame.channel, &once), once);
        }
        left = &left[frame.size..];
    }
});
