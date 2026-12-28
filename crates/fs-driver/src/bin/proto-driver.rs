//! The wire protocol from the outside, for `tests/programs/proto.py`. Never installed.
//!
//! ```text
//! greeting HEX   ->  "is VERSION BUILD BYTES", "incomplete" or "other"
//! frames HEX     ->  for each frame "refused", or what was understood, encoded again (hex);
//!                    then "malformed", "partial" or "end"
//! ```
//!
//! What a decoder takes but nobody uses is left out of the encoding: the session of a job that reads
//! nothing here, an upload's token elsewhere, flags of a scan that mean nothing there.

use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Write as _, stdin, stdout};
use std::process::ExitCode;

use proto::{FromServer, decode, encode, next_frame, read_greeting};

fn from_hex(hex: &str) -> Option<Vec<u8>> {
    let digits: Option<Vec<u8>> =
        hex.chars().map(|c| c.to_digit(16).and_then(|d| u8::try_from(d).ok())).collect();
    digits?
        .chunks(2)
        .map(|pair| {
            pair.iter().try_fold(0_u8, |byte, digit| byte.checked_mul(16)?.checked_add(*digit))
        })
        .collect()
}

/// What was understood, encoded again.
fn again(frame: &proto::Frame<'_>) -> Option<String> {
    let message = decode(frame).ok()?;
    let mut out = Vec::new();
    encode(&mut out, frame.channel, &message).ok()?;
    let mut hex = String::with_capacity(out.len().saturating_mul(2));
    for byte in out {
        write!(hex, "{byte:02x}").ok()?;
    }
    Some(hex)
}

fn frames(mut input: &[u8]) -> String {
    let mut said = String::new();
    loop {
        match next_frame(input) {
            Ok(Some(frame)) => {
                said.push_str(again(&frame).as_deref().unwrap_or("refused"));
                said.push(' ');
                input = input.get(frame.size..).unwrap_or_default();
            }
            Ok(None) => return said + if input.is_empty() { "end" } else { "partial" },
            Err(_) => return said + "malformed",
        }
    }
}

fn greeting(input: &[u8]) -> String {
    match read_greeting(input) {
        FromServer::Greeting(greeting, size) => {
            format!("is {} {} {size}", greeting.version, greeting.build)
        }
        FromServer::Incomplete => "incomplete".to_owned(),
        FromServer::Other => "other".to_owned(),
    }
}

fn main() -> ExitCode {
    for line in BufReader::new(stdin()).lines() {
        let Ok(line) = line else { return ExitCode::FAILURE };
        let input = line.split_once(' ').and_then(|(what, hex)| Some((what, from_hex(hex)?)));
        let said = match input {
            Some(("frames", input)) => frames(&input),
            Some(("greeting", input)) => greeting(&input),
            Some(_) | None => return ExitCode::from(2),
        };
        if writeln!(stdout(), "{said}").is_err() {
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}
