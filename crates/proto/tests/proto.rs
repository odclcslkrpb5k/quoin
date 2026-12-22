//! What can be said comes through whole, in frames that aren't too long, and nothing that arrives
//! does more than be refused. What the C version makes of the same bytes is compared by
//! tests/programs/proto.py.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

use base::{Details, Entry, EntryKind, Error, GitFolder, GitState, Kind, Scan};
use proptest::prelude::*;
use proto::{
    DATA_MAX, FRAME_MAX, FromServer, Malformed, Message, SERVER_CHANNEL, Unsendable, VERSION, Work,
    decode, encode, encode_data, fits_in_a_job, greeting, next_frame, read_greeting,
};

/// Every frame in `bytes`, its size checked.
fn messages(mut bytes: &[u8]) -> Result<Vec<Message>, Malformed> {
    let mut all = Vec::new();
    while let Some(frame) = next_frame(bytes)? {
        if frame.size > FRAME_MAX + 4 {
            return Err(Malformed);
        }
        all.push(decode(&frame)?);
        bytes = bytes.get(frame.size..).ok_or(Malformed)?;
    }
    if bytes.is_empty() { Ok(all) } else { Err(Malformed) }
}

fn sent(message: &Message) -> Result<Vec<u8>, Unsendable> {
    let mut out = Vec::new();
    encode(&mut out, SERVER_CHANNEL | 7, message).map(|()| out)
}

fn received(message: &Message) -> Vec<Message> {
    sent(message).map(|bytes| messages(&bytes).unwrap_or_default()).unwrap_or_default()
}

/// 100,000 names, the longest that there are: about 25 frames.
fn many_names() -> impl Iterator<Item = OsString> {
    (0..100_000).map(|n| format!("{n:0>255}").into())
}

fn entry(name: OsString) -> Entry {
    Entry {
        name,
        kind: EntryKind::File,
        is_link: false,
        is_unreadable: false,
        is_executable: true,
        size: 5,
        mtime_ns: -1,
    }
}

#[test]
fn long_lists_are_split_and_only_the_last_part_ends_them() {
    let entries: Vec<_> = many_names().map(entry).collect();
    let chunk = |is_first, is_last, free, entries| Scan::Chunk {
        is_first,
        is_last,
        is_live: true,
        free,
        entries,
    };
    let got = received(&Message::Scan(chunk(true, true, Some(9), entries.clone())));
    assert!(got.len() > 20);
    let last = got.len() - 1;
    let mut all = Vec::new();
    for (i, message) in got.into_iter().enumerate() {
        assert!(
            matches!(&message, Message::Scan(Scan::Chunk { is_first, is_last, is_live: true, free, .. })
                if *is_first == (i == 0) && *is_last == (i == last) && free.is_some() == (i == last)),
            "part {i}"
        );
        if let Message::Scan(Scan::Chunk { entries, .. }) = message {
            all.extend(entries);
        }
    }
    assert_eq!(all, entries);

    let details = || Details { mode: 0o100_644, ..Details::default() };
    let listed: Vec<_> = many_names().map(|name| (name, details())).collect();
    let got = received(&Message::Listing { entries: listed.clone(), is_last: true });
    let ends: Vec<_> =
        got.iter().map(|m| matches!(m, Message::Listing { is_last: true, .. })).collect();
    assert_eq!(ends.iter().filter(|&&end| end).count(), 1);
    assert_eq!(ends.last(), Some(&true));
    let mut all = Vec::new();
    for message in got {
        if let Message::Listing { entries, .. } = message {
            all.extend(entries);
        }
    }
    assert_eq!(all, listed);

    let names: Vec<_> = many_names().collect();
    let mut all = Vec::new();
    for message in received(&Message::Created(names.clone())) {
        if let Message::Created(names) = message {
            all.extend(names);
        }
    }
    assert_eq!(all, names);
}

#[test]
fn what_is_gone_is_told_before_what_is_new() {
    let removed: Vec<_> = many_names().collect();
    let entries: Vec<_> = many_names().map(entry).collect();
    let got = received(&Message::Scan(Scan::Change {
        free: Some(1),
        removed: removed.clone(),
        entries: entries.clone(),
    }));
    let (mut all_removed, mut all_entries, mut told) = (Vec::new(), Vec::new(), 0);
    for message in got {
        if let Message::Scan(Scan::Change { free, removed, entries }) = message {
            assert!(removed.is_empty() || all_entries.is_empty(), "removed after it was added");
            told += usize::from(free.is_some());
            all_removed.extend(removed);
            all_entries.extend(entries);
        }
    }
    assert!(all_removed == removed && all_entries == entries);
    assert_eq!(told, 1);
    // A new name replaces the old one at once, not in two steps.
    let renamed = Message::Scan(Scan::Change {
        free: None,
        removed: vec!["old".into()],
        entries: vec![entry("new".into())],
    });
    assert_eq!(received(&renamed), vec![renamed]);
}

#[test]
fn a_big_status_comes_in_pieces() {
    let names: Vec<_> = many_names().map(|name| (name, GitState::Modified)).collect();
    let folder = GitFolder { summary: Some("main".into()), names, ..GitFolder::default() };
    let got = received(&Message::Git { folder: Some(folder.clone()), more: false });
    let (mut all, last) = (Vec::new(), got.len() - 1);
    for (i, message) in got.into_iter().enumerate() {
        if let Message::Git { folder: Some(part), more } = message {
            assert_eq!(more, i < last);
            assert_eq!(part.summary, folder.summary);
            all.extend(part.names);
        }
    }
    assert_eq!(all, folder.names);
    let none = Message::Git { folder: None, more: false };
    assert_eq!(received(&none), vec![none]);
}

/// The C version ended the program here.
#[test]
fn what_is_too_long_is_an_error_and_sends_nothing() {
    let path = |length| Message::Watch(format!("/{}", "p".repeat(length)).into());
    assert!(sent(&path(4094)).is_ok());
    let mut out = b"before".to_vec();
    let no_name = |name: &str| Message::Created(vec!["fine".into(), name.into()]);
    for message in [
        path(4095),
        path(70_000),
        no_name(&"n".repeat(256)),
        no_name("n\0"),
        Message::Data(vec![0; DATA_MAX + 1]),
        Message::Job(Work::Run { folder: "/".into(), command: Vec::new() }),
    ] {
        assert_eq!(encode(&mut out, 1, &message), Err(Unsendable));
        assert_eq!(out, b"before");
    }
}

#[test]
fn a_long_text_is_cut_between_characters() {
    let failed = |text: String| Message::Failed(Error::new(Kind::Busy, text));
    let got = received(&failed("€".repeat(500)));
    assert_eq!(got, vec![failed("€".repeat(341))]);
    assert_eq!(received(&failed("a\0b".to_owned())), vec![failed("a".to_owned())]);
}

#[test]
fn commands_have_limits() {
    let words = |count: usize, length: usize| vec![OsString::from("w".repeat(length)); count];
    assert!(fits_in_a_job(&words(1, 4095)));
    assert!(!fits_in_a_job(&words(1, 4096)));
    assert!(fits_in_a_job(&words(4096, 1)));
    assert!(!fits_in_a_job(&words(4097, 1)));
    assert!(!fits_in_a_job(&words(200, 4000)));
    assert!(!fits_in_a_job(&[]));
    assert!(!fits_in_a_job(&["".into(), "x".into()]));
}

#[test]
fn pieces_of_files_go_the_short_way_too() {
    let mut out = Vec::new();
    assert!(encode_data(&mut out, 3, b"abc").is_ok());
    assert_eq!(messages(&out), Ok(vec![Message::Data(b"abc".to_vec())]));
    assert!(encode_data(&mut out, 3, &vec![0; DATA_MAX + 1]).is_err());
}

#[test]
fn the_greeting_is_understood() {
    let line = greeting("f2e34f106d6e");
    let FromServer::Greeting(read, size) = read_greeting(&line) else {
        assert!(line.is_empty(), "not understood");
        return;
    };
    assert_eq!((read.version, read.build.as_str(), size), (VERSION, "f2e34f106d6e", line.len()));
    let start = line.get(..line.len() - 1).unwrap_or_default();
    assert_eq!(read_greeting(start), FromServer::Incomplete);
    assert_eq!(read_greeting(b"Welcome to example\n"), FromServer::Other);
}

proptest! {
    /// Whatever arrives: an answer, and what is understood is understood the same when it is said
    /// again. The fuzzer does more of this.
    #[test]
    fn anything_may_arrive(
        kind in prop_oneof![0_u8..18, 64_u8..80, any::<u8>()],
        payload in proptest::collection::vec(prop_oneof![Just(0_u8), 0_u8..12, any::<u8>()], 0..200),
    ) {
        let length = u32::try_from(payload.len()).unwrap_or(0).saturating_add(9);
        let bytes = [&length.to_le_bytes()[..], &[kind], &7_u64.to_le_bytes(), &payload].concat();
        if let Ok(all) = messages(&bytes) {
            for message in all {
                prop_assert_eq!(received(&message), vec![message]);
            }
        }
        // Until all of it is there, nothing is.
        if next_frame(&bytes).is_ok() {
            let start = bytes.split_last().map_or(&[][..], |(_, start)| start);
            prop_assert!(matches!(next_frame(start), Ok(None)));
        }
    }

    #[test]
    fn names_come_through_byte_by_byte(
        name in proptest::collection::vec(1_u8..=255, 1..255)
            .prop_filter("a name", |n| !n.contains(&b'/') && n != b"." && n != b".."),
    ) {
        let message = Message::Created(vec![OsString::from_vec(name)]);
        prop_assert_eq!(received(&message), vec![message]);
    }
}
