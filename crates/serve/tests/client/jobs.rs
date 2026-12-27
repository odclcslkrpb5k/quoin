//! Jobs, on this machine and on others: the C version's cases, and every way that files can go.

use std::ffi::OsString;
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::time::Duration;

use base::{Choice, Error, Kind};
use client::{Done, Pasted, Report, Task, are_on_one_machine};
use fs::NewItem;
use logic::Place;
use proto::Question;

use crate::common::{Desk, PATIENCE, host};

#[test]
fn a_question_waits_for_its_answer() {
    let desk = Desk::new();
    desk.machine.put("a/f.txt", "new");
    desk.machine.put("b/f.txt", "old");
    let copy = || Task::Copy { what: vec![desk.here("a/f.txt")], into: desk.here("b") };
    let (done, result, questions) = desk.work(copy(), Choice::KeepBoth);
    assert_eq!((done.created, result), (vec![OsString::from("f (1).txt")], Ok(())));
    assert!(matches!(questions.as_slice(), [Question::Conflict { .. }]));

    let (job, reports) = desk.start(copy());
    let question = reports.iter().find(|report| matches!(report, Report::Question(_)));
    assert!(question.is_some());
    std::thread::sleep(Duration::from_millis(50));
    assert!(reports.try_recv().is_err(), "it goes on without an answer");
    job.cancel();
    let Ok(Report::Finished(_, result)) = reports.recv_timeout(PATIENCE) else {
        panic!("it doesn't end")
    };
    assert_eq!(result, Err(Error::cancelled()));
}

#[test]
fn a_job_needs_nobody_who_listens() {
    let desk = Desk::new();
    desk.machine.put("h/f.txt", "x");
    desk.machine.folder("i");
    let what = vec![desk.here("h/f.txt")];
    drop(desk.start(Task::Move { what, into: desk.here("i") }));
    crate::common::wait_until("the file", || {
        desk.machine.has("i/f.txt") && !desk.machine.has("h/f.txt")
    });
}

#[test]
fn small_things_work_here_and_there() {
    let desk = Desk::new();
    let machine = &desk.machine;
    for (side, folder) in [("here", desk.here("k1")), ("there", desk.there("k2"))] {
        let under = if side == "here" { "k1" } else { "k2" };
        machine.folder(under);
        let at = |name: &str| folder.join(name.as_ref()).expect("a place");
        let has = |name: &str| machine.has(&format!("{under}/{name}"));
        let create =
            |name: &str, item| Task::Create { folder: folder.clone(), name: name.into(), item };
        let done = desk.quietly(create("New Folder", NewItem::Folder));
        assert_eq!(done.created, ["New Folder"], "{side}");
        assert_eq!(desk.kind_of_failure(create("New Folder", NewItem::File)), Some(Kind::Exists));
        desk.quietly(create("a", NewItem::File));
        let rename = |to: &str| Task::Rename { what: at("a"), name: to.into() };
        assert_eq!(desk.kind_of_failure(rename("New Folder")), Some(Kind::Exists));
        assert_eq!(desk.quietly(rename("a.sh")).created, ["a.sh"], "{side}");

        // Not for a folder: it asks, and does the other one.
        let what = vec![at("New Folder"), at("a.sh")];
        let (_, result, questions) =
            desk.work(Task::SetExecutable { what, executable: true }, Choice::Skip);
        assert_eq!((result, questions.len()), (Ok(()), 1), "{side}");
        let mode = || {
            let file = machine.at(under).join("a.sh");
            file.metadata().expect("a file").permissions().mode() & 0o777
        };
        assert_eq!(mode() & 0o100, 0o100, "{side}");
        desk.quietly(Task::SetPermissions { what: at("a.sh"), rwx: 0o600 });
        assert_eq!(mode(), 0o600, "{side}");

        desk.quietly(Task::Delete(vec![at("a.sh"), at("New Folder")]));
        assert!(!has("a.sh") && !has("New Folder"), "{side}");
    }
}

#[test]
fn files_go_every_way() {
    let desk = Desk::new();
    let machine = &desk.machine;
    let other = |path: &str| Place::there(&host("ws2"), &machine.at(path)).expect("a place");
    let mut number = 0;
    for is_move in [false, true] {
        for from in 0..3 {
            for to in 0..3 {
                number += 1;
                let (source, target) = (format!("from{number}/f"), format!("to{number}"));
                machine.put(&source, "text");
                machine.folder(&target);
                let place = |side: i32, path: &str| match side {
                    0 => desk.here(path),
                    1 => desk.there(path),
                    _ => other(path),
                };
                let (what, into) = (vec![place(from, &source)], place(to, &target));
                let task =
                    if is_move { Task::Move { what, into } } else { Task::Copy { what, into } };
                let done = desk.quietly(task);
                let case = format!("from {from} to {to}, a move: {is_move}");
                assert_eq!(done.created, ["f"], "{case}");
                assert_eq!(machine.text(&format!("{target}/f")), "text", "{case}");
                assert_eq!(machine.has(&source), !is_move, "{case}");
            }
        }
    }
}

#[test]
fn files_of_several_machines_do_not_go_together() {
    let desk = Desk::new();
    desk.machine.put("r/f", "keep");
    let both = vec![desk.here("r/f"), desk.there("r/f")];
    assert!(!are_on_one_machine(&both) && are_on_one_machine(&both[..1]));
    let copy = Task::Copy { what: both.clone(), into: desk.here("r") };
    assert_eq!(desk.kind_of_failure(copy), Some(Kind::NotSupported));
    assert_eq!(desk.kind_of_failure(Task::Delete(both)), Some(Kind::NotSupported));
    assert!(desk.machine.has("r/f"));
}

/// Both names, and this machine itself, are the same one: what each calls itself tells.
#[test]
fn a_folder_does_not_go_into_itself_by_way_of_another_machine() {
    let desk = Desk::new();
    desk.machine.put("d/f", "keep");
    desk.machine.folder("d/sub");
    let other = |path: &str| Place::there(&host("ws2"), &desk.machine.at(path)).expect("a place");
    for (what, into) in [
        (desk.here("d"), desk.there("d/sub")),
        (desk.there("d"), desk.here("d/sub")),
        (desk.there("d"), other("d/sub")),
    ] {
        for is_move in [false, true] {
            let (what, into) = (vec![what.clone()], into.clone());
            let case = format!("{what:?} into {into:?}, a move: {is_move}");
            let task = if is_move { Task::Move { what, into } } else { Task::Copy { what, into } };
            let (_, result, questions) = desk.work(task, Choice::Cancel);
            let why = result.expect_err(&case);
            assert!(why.text.contains("inside itself"), "{case}: {why:?}");
            assert_eq!(questions, [], "{case}");
            assert!(desk.machine.has("d/f") && !desk.machine.has("d/sub/d"), "{case}");
        }
    }
}

#[test]
fn what_has_no_trash_is_only_deleted_if_the_user_says_so() {
    for (answer, stays) in [(Choice::Skip, true), (Choice::Cancel, true), (Choice::Replace, false)]
    {
        let desk = Desk::new();
        // Where the trash would be is a file: this user's here, and that of the one there.
        desk.machine.put("home/data/Trash", "");
        desk.machine.put(".local/share/Trash", "");
        for (name, file) in [("here", desk.here("here/f")), ("there", desk.there("there/f"))] {
            let path = format!("{name}/f");
            desk.machine.put(&path, "keep");
            let (_, _, questions) = desk.work(Task::Trash(vec![file]), answer);
            assert!(matches!(questions.as_slice(), [Question::Untrashable(_)]), "{questions:?}");
            assert_eq!(desk.machine.has(&path), stays, "{name}, {answer:?}");
        }
    }
}

#[test]
fn a_machine_out_of_reach_changes_nothing_here() {
    let desk = Desk::new();
    desk.machine.put("mode", "deny");
    desk.machine.put("r/f", "keep");
    for task in [
        Task::Delete(vec![desk.there("r/f")]),
        Task::Trash(vec![desk.there("r/f")]),
        Task::Move { what: vec![desk.here("r/f")], into: desk.there("r") },
        Task::Rename { what: desk.there("r/f"), name: "renamed".into() },
        Task::Create { folder: desk.there("r"), name: "new".into(), item: NewItem::File },
        Task::SetPermissions { what: desk.there("r/f"), rwx: 0 },
    ] {
        assert_eq!(desk.kind_of_failure(task), Some(Kind::Failed));
    }
    let names = std::fs::read_dir(desk.machine.at("r")).expect("a folder");
    assert_eq!(names.flatten().map(|entry| entry.file_name()).collect::<Vec<_>>(), ["f"]);
    assert_eq!(desk.machine.text("r/f"), "keep");
}

#[test]
fn a_file_is_fetched_edited_and_put_back() {
    let desk = Desk::new();
    let machine = &desk.machine;
    let real = machine.put("ed/real.txt", "v1");
    std::os::unix::fs::symlink("real.txt", machine.at("ed/link.txt")).expect("a link");
    let (one, two) = (machine.folder("one"), machine.folder("two"));
    let files = vec![(desk.there("ed/link.txt"), one.clone()), (desk.there("ed"), two)];
    let (done, result, questions) = desk.work(Task::Fetch(files), Choice::Skip);
    assert_eq!((result, questions.len()), (Ok(()), 1), "a folder can't be opened so");
    let [fetched] = done.fetched.as_slice() else { panic!("one file: {done:?}") };
    assert_eq!((fetched.index, &fetched.here), (0, &one.join("link.txt")));
    assert_eq!(fetched.there.path_there(), real.as_os_str().as_encoded_bytes());
    let mode = fetched.here.metadata().expect("a file").permissions().mode();
    assert_eq!(mode & 0o777, 0o600);

    machine.put("one/link.txt", "v2");
    let upload = || Task::Upload {
        from: fetched.here.clone(),
        over: fetched.there.clone(),
        opened: fetched.was_read,
    };
    assert!(desk.quietly(upload()).uploaded.is_some());
    assert_eq!(machine.text("ed/real.txt"), "v2");
    // It isn't what was opened any more.
    let (done, result, questions) = desk.work(upload(), Choice::Skip);
    assert_eq!((result, done.uploaded), (Ok(()), None));
    assert!(matches!(questions.as_slice(), [Question::Upload { is_linked: false, .. }]));
}

#[test]
fn a_cancelled_file_is_not_there_to_be_opened() {
    let desk = Desk::new();
    let size = 256 << 20;
    for name in ["d/small", "d/big"] {
        desk.machine.put(name, "x");
    }
    let big = std::fs::File::options().write(true).open(desk.machine.at("d/big")).expect("it");
    big.set_len(size).expect("a sparse file");
    let into = ["one", "two"].map(|name| desk.machine.folder(name));
    let files = [desk.there("d/small"), desk.there("d/big")].into_iter().zip(into).collect();
    let (job, reports) = desk.start(Task::Fetch(files));
    let far = reports.iter().find_map(|report| match report {
        Report::Progress { done, total, .. } if done > 1 => Some((done, total)),
        Report::Progress { .. } | Report::Question(_) | Report::Finished(..) => None,
    });
    job.cancel();
    assert!(far.is_some_and(|(done, total)| done < total), "it was cancelled on the way: {far:?}");
    let end = reports.iter().find_map(|report| match report {
        Report::Finished(done, result) => Some((done.fetched, result)),
        Report::Progress { .. } | Report::Question(_) => None,
    });
    assert_eq!(end, Some((vec![], Err(Error::cancelled()))));
    assert!(!desk.machine.has("one/small") && !desk.machine.has("two/big"));
}

#[test]
fn a_cancelled_copy_stops_on_the_other_machine() {
    /// So many that they aren't all copied before the word to stop comes.
    const FILES: usize = 20_000;
    let desk = Desk::new();
    let from = desk.machine.folder("many");
    desk.machine.folder("into");
    for number in 0..FILES {
        std::fs::write(from.join(number.to_string()), "x").expect("a file");
    }
    let task = Task::Copy { what: vec![desk.there("many")], into: desk.there("into") };
    let (job, reports) = desk.start(task);
    let is_under_way = |report| matches!(report, Report::Progress { done, .. } if done > 0);
    assert!(reports.iter().any(is_under_way));
    job.cancel();
    let result = reports.iter().find_map(|report| match report {
        Report::Finished(_, result) => Some(result),
        Report::Progress { .. } | Report::Question(_) => None,
    });
    assert_eq!(result, Some(Err(Error::cancelled())));
    let count = || {
        let copied = std::fs::read_dir(desk.machine.at("into/many"));
        copied.map_or(0, Iterator::count)
    };
    let copied = count();
    assert!(copied < FILES, "it went on to the end");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(count(), copied, "it goes on");
}

#[test]
fn commands_run_there_until_one_fails() {
    let desk = Desk::new();
    desk.machine.put("run/f", "");
    let task = |scripts: &[&str]| {
        let command = |script: &&str| ["sh", "-c", script].map(OsString::from).to_vec();
        let commands = scripts.iter().map(command).collect();
        Task::Run { folder: desk.there("run"), what: vec![], commands }
    };
    desk.quietly(task(&["echo 1 > one", "echo 2 > two"]));
    assert_eq!(desk.machine.text("run/two"), "2\n");
    let (_, result, _) = desk.work(task(&["echo no >&2; exit 3", "echo 3 > three"]), Choice::Skip);
    assert!(result.is_err_and(|why| why.text.contains("no")));
    assert!(!desk.machine.has("run/three"));
    assert_eq!(desk.kind_of_failure(task(&[])), Some(Kind::InvalidArgument));
}

#[test]
fn what_is_pasted_becomes_a_file() {
    let desk = Desk::new();
    desk.machine.folder("s");
    let save = |text: &str, name: &str, into: Place| Task::Save {
        what: Pasted::Bytes(text.as_bytes().into()),
        name: name.into(),
        into,
    };
    let done = desk.quietly(save("PNG", "Pasted image.png", desk.here("s")));
    assert_eq!(done.created, ["Pasted image.png"]);
    let again = save("other", "Pasted image.png", desk.there("s"));
    let (done, result, questions) = desk.work(again, Choice::KeepBoth);
    assert_eq!((result, questions.len()), (Ok(()), 1));
    assert_eq!(done.created, ["Pasted image (1).png"]);
    assert_eq!(desk.machine.text("s/Pasted image.png"), "PNG");
    assert_eq!(desk.machine.text("s/Pasted image (1).png"), "other");
    let nowhere = save("x", "a/b", desk.here("s"));
    assert_eq!(desk.kind_of_failure(nowhere), Some(Kind::InvalidFilename));
    assert_eq!(desk.staged(), 0);
}

/// Answers one request on a connection.
fn serve(mut to: TcpStream) -> std::io::Result<()> {
    let mut request = String::new();
    let mut from = BufReader::new(to.try_clone()?);
    from.read_line(&mut request)?;
    let mut line = String::new();
    while from.read_line(&mut line)? > 2 {
        line.clear();
    }
    let answer = |status: &str, more: &str| format!("HTTP/1.0 {status}\r\n{more}\r\n");
    let path = request.split(' ').nth(1).unwrap_or_default();
    match path {
        "/file" => to.write_all((answer("200 OK", "") + "the file").as_bytes()),
        "/redirect" => to.write_all(answer("302 Found", "Location: /file\r\n").as_bytes()),
        "/to-file" => {
            to.write_all(answer("302 Found", "Location: file:///etc/passwd\r\n").as_bytes())
        }
        "/slow" => {
            to.write_all(answer("200 OK", "").as_bytes())?;
            loop {
                to.write_all(&[b'x'; 16384])?; // more than curl keeps for itself
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        _ => to.write_all(answer("404 Not Found", "").as_bytes()),
    }
}

/// A web server on this machine, until the test ends.
fn web_server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("an address").port();
    std::thread::spawn(move || {
        for connection in listener.incoming().flatten() {
            std::thread::spawn(move || serve(connection));
        }
    });
    format!("http://127.0.0.1:{port}")
}

#[test]
fn a_download_is_whole_or_nothing() {
    let desk = Desk::new();
    let into: PathBuf = desk.machine.folder("dl");
    let server = web_server();
    let get = |url: String, name: &str| Task::Save {
        what: Pasted::Url(url),
        name: name.into(),
        into: desk.here("dl"),
    };
    desk.quietly(get(format!("{server}/redirect"), "file"));
    assert_eq!(desk.machine.text("dl/file"), "the file");
    let (_, result, _) = desk.work(get(format!("{server}/missing"), "missing"), Choice::Skip);
    assert_eq!(result.map_err(|why| why.text), Err("The requested URL returned error: 404".into()));
    for url in [format!("{server}/to-file"), "file:///etc/passwd".into(), "--version".into()] {
        assert_eq!(desk.kind_of_failure(get(url, "wrong")), Some(Kind::Failed));
    }

    let (job, reports) = desk.start(get(format!("{server}/slow"), "slow"));
    let has_begun = |report| matches!(report, Report::Progress { done: 1.., .. });
    assert!(reports.iter().any(has_begun));
    job.cancel();
    let last = reports.iter().last();
    assert_eq!(last, Some(Report::Finished(Done::default(), Err(Error::cancelled()))));
    let names = std::fs::read_dir(into).expect("a folder").flatten();
    assert_eq!(names.map(|entry| entry.file_name()).collect::<Vec<_>>(), ["file"]);
    assert_eq!(desk.staged(), 0);
}
