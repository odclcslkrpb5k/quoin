//! File operations from the command line, for `tests/programs/fileops.py`. Never installed.
//!
//! ```text
//! fileops-driver [--other-disk] [--flush-fails] [--plain-rename] [--step] COMMAND ARGUMENT...
//!   copy|move DEST SOURCE...     trash|delete SOURCE...
//!   upload TARGET EDITED [BASE]  BASE: as TOKEN below; without it, the target as it is now
//!   rename PATH NAME             create file|folder DIR NAME
//!   executable on|off PATH...    permissions OCTAL PATH
//!   info PATH                    free-name DIR NAME      numbered-name NAME N
//!   errors                       each errno, with the kind of error it is
//! ```
//!
//! `--other-disk`: moves act as if the destination were on another disk. `--flush-fails`: making a copy
//! durable fails. `--plain-rename`: as if the filesystem didn't know `RENAME_NOREPLACE`, like NFS.
//! `--step`: also ask at every progress report.
//!
//! Lines out: a word, then fields, separated by tabs, each escaped as in C. A line that ends in "?"
//! waits for an answer, one line: the test may change files before it answers.
//!
//! ```text
//! conflict? SOURCE DEST file|folder       replace|skip|both|cancel, or "all " and one
//! error? PATH CODE MESSAGE                skip|cancel
//! untrashable? PATH                       delete|keep
//! progress? DONE TOTAL PATH               go|cancel
//! upload? TARGET changed|linked           replace|skip|both|cancel
//! created NAME      value NAME VALUE      token TOKEN      flushes N
//! ok, or failed CODE MESSAGE              always the last line
//! ```
//!
//! CODE is the name of the kind of error, or "other". Exit status 0 when the last line was printed,
//! whatever it says; 2: bad arguments or answers.

use std::ffi::{OsStr, OsString};
use std::io::{self, BufRead, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use base::{Choice, Error, Kind, Token};
use fs::{Answer, Home, Hooks, Job, Local, NewItem, Settings, Trial, Upload};

/// The last errno there is, `EHWPOISON`.
const ERRNO_MAX: i32 = 133;

/// Why it can't go on: bad arguments, or answers.
struct Bad(&'static str);

/// Who asks by a line and reads the answer.
#[derive(Default)]
struct Driver {
    step: bool,
    cancelled: bool,
    /// The first bad answer: from then on everything is cancelled.
    bad: Option<Bad>,
}

/// As `GLib`'s `g_strescape` writes it.
fn escaped(out: &mut Vec<u8>, field: &[u8]) {
    for &byte in field {
        let letter = match byte {
            0x08 => b'b',
            0x0C => b'f',
            b'\n' => b'n',
            b'\r' => b'r',
            b'\t' => b't',
            0x0B => b'v',
            b'\\' | b'"' => byte,
            b' '..=b'~' => {
                out.push(byte);
                continue;
            }
            _ => {
                out.extend(format!("\\{byte:03o}").bytes());
                continue;
            }
        };
        out.extend([b'\\', letter]);
    }
}

fn line(word: &str, fields: &[&OsStr]) -> Result<(), Bad> {
    let mut out = word.as_bytes().to_vec();
    for field in fields {
        out.push(b'\t');
        escaped(&mut out, field.as_bytes());
    }
    out.push(b'\n');
    let mut stdout = io::stdout();
    stdout.write_all(&out).and_then(|()| stdout.flush()).map_err(|_gone| Bad("output: gone"))
}

fn value(name: &str, text: impl AsRef<OsStr>) -> Result<(), Bad> {
    line("value", &[OsStr::new(name), text.as_ref()])
}

fn choice(word: &str) -> Result<Choice, Bad> {
    match word {
        "replace" => Ok(Choice::Replace),
        "skip" => Ok(Choice::Skip),
        "both" => Ok(Choice::KeepBoth),
        "cancel" => Ok(Choice::Cancel),
        _ => Err(Bad("answer")),
    }
}

impl Driver {
    /// Asks, and has `read` make sense of the answer. `otherwise`: what to do when there is none.
    fn ask<T>(
        &mut self,
        word: &str,
        fields: &[&OsStr],
        otherwise: T,
        read: impl FnOnce(&str) -> Result<T, Bad>,
    ) -> T {
        let asked = line(word, fields).and_then(|()| {
            let mut answer = String::new();
            match io::stdin().lock().read_line(&mut answer) {
                Ok(1..) => read(answer.trim_end()),
                Ok(0) | Err(_) => Err(Bad("answer: none came")),
            }
        });
        asked.unwrap_or_else(|bad| {
            self.bad.get_or_insert(bad);
            self.cancelled = true;
            otherwise
        })
    }
}

impl Hooks for Driver {
    fn conflict(&mut self, from: &Path, to: &Path, to_is_folder: bool) -> (Choice, bool) {
        let what = OsStr::new(if to_is_folder { "folder" } else { "file" });
        let none = (Choice::Cancel, false);
        self.ask(
            "conflict?",
            &[from.as_os_str(), to.as_os_str(), what],
            none,
            |answer| match answer.strip_prefix("all ") {
                Some(rest) => Ok((choice(rest)?, true)),
                None => Ok((choice(answer)?, false)),
            },
        )
    }

    fn error(&mut self, path: &Path, error: &Error) -> Answer {
        let fields = [path.as_os_str(), OsStr::new(error.kind.name()), OsStr::new(&error.text)];
        self.ask("error?", &fields, Answer::Cancel, |answer| match answer {
            "skip" => Ok(Answer::Skip),
            "cancel" => Ok(Answer::Cancel),
            _ => Err(Bad("answer")),
        })
    }

    fn untrashable(&mut self, path: &Path) -> bool {
        self.ask("untrashable?", &[path.as_os_str()], false, |answer| match answer {
            "delete" => Ok(true),
            "keep" => Ok(false),
            _ => Err(Bad("answer")),
        })
    }

    fn progress(&mut self, done: u64, total: u64, current: &Path) {
        if !self.step || self.cancelled {
            return;
        }
        let (done, total) = (done.to_string(), total.to_string());
        let fields = [OsStr::new(&done), OsStr::new(&total), current.as_os_str()];
        let cancelled = self.ask("progress?", &fields, true, |answer| match answer {
            "go" => Ok(false),
            "cancel" => Ok(true),
            _ => Err(Bad("answer")),
        });
        self.cancelled |= cancelled;
    }

    fn is_cancelled(&mut self) -> bool {
        self.cancelled
    }

    fn upload_conflict(&mut self, target: &Path, linked: bool) -> Choice {
        let why = OsStr::new(if linked { "linked" } else { "changed" });
        self.ask("upload?", &[target.as_os_str(), why], Choice::Cancel, choice)
    }
}

fn token(text: &OsStr) -> Option<Token> {
    let numbers: Option<Vec<u64>> = text.to_str()?.split(':').map(|n| n.parse().ok()).collect();
    let &[dev, ino, size, nlink, mtime, ctime] = numbers?.as_slice() else {
        return None;
    };
    let (mtime_ns, ctime_ns) = (i64::try_from(mtime).ok()?, i64::try_from(ctime).ok()?);
    Some(Token { dev, ino, size, nlink, mtime_ns, ctime_ns })
}

/// Outer: what the driver itself can't go on after. Inner: how the operation went.
type Done = Result<Result<(), Error>, Bad>;

fn upload(args: &[OsString], driver: &mut Driver, settings: &Settings) -> Done {
    let (target, from, base) = match args {
        [target, from] => {
            let now = fs::details(Path::new(target)).map_err(|_none| Bad("target"))?;
            (target, from, now.token())
        }
        [target, from, base] => (target, from, token(base).ok_or(Bad("token"))?),
        _ => return Err(Bad("arguments")),
    };
    let upload = Upload { from: Path::new(from), target: Path::new(target), base };
    match fs::upload(&mut Local, &upload, driver, settings) {
        Ok(None) => Ok(Ok(())),
        Ok(Some(written)) => {
            let Token { dev, ino, size, nlink, mtime_ns, ctime_ns } = written.token;
            let token = format!("{dev}:{ino}:{size}:{nlink}:{mtime_ns}:{ctime_ns}");
            line("created", &[&written.name])?;
            line("token", &[OsStr::new(&token)])?;
            Ok(Ok(()))
        }
        Err(why) => Ok(Err(why)),
    }
}

fn info(path: &OsStr) -> Done {
    let info = match fs::info(Path::new(path)) {
        Ok(info) => info,
        Err(why) => return Ok(Err(why)),
    };
    value("mode", format!("{:o}", info.mode))?;
    value(
        "link",
        match (&info.link, info.dangling) {
            (None, _) => "no",
            (Some(_), false) => "yes",
            (Some(_), true) => "dangling",
        },
    )?;
    if let Some(target) = &info.link {
        value("target", target)?;
    }
    value("size", info.size.to_string())?;
    value("uid", info.uid.to_string())?;
    value("gid", info.gid.to_string())?;
    value("atime", info.atime_ns.to_string())?;
    value("mtime", info.mtime_ns.to_string())?;
    value("ctime", info.ctime_ns.to_string())?;
    Ok(Ok(()))
}

fn tree(job: Job<'_>, paths: &[OsString], driver: &mut Driver, settings: &Settings) -> Done {
    let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    if paths.is_empty() {
        return Err(Bad("arguments"));
    }
    let outcome = fs::run(&mut Local, job, &paths, driver, settings);
    for name in &outcome.created {
        line("created", &[name])?;
    }
    line("flushes", &[OsStr::new(&outcome.flushes.to_string())])?;
    Ok(outcome.result)
}

fn run(command: &str, args: &[OsString], driver: &mut Driver, settings: &Settings) -> Done {
    match (command, args) {
        ("copy", [into, paths @ ..]) => {
            tree(Job::Copy { into: Path::new(into) }, paths, driver, settings)
        }
        ("move", [into, paths @ ..]) => {
            tree(Job::Move { into: Path::new(into) }, paths, driver, settings)
        }
        ("trash", paths) => tree(Job::Trash, paths, driver, settings),
        ("delete", paths) => tree(Job::Delete, paths, driver, settings),
        ("upload", args) => upload(args, driver, settings),
        ("rename", [path, name]) => Ok(fs::rename(Path::new(path), name)),
        ("create", [what, folder, name]) => {
            let what = if what == "folder" { NewItem::Folder } else { NewItem::File };
            Ok(fs::create(Path::new(folder), name, what))
        }
        ("executable", [on, paths @ ..]) if !paths.is_empty() => {
            let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
            Ok(fs::set_executable_each(&paths, on == "on", driver))
        }
        ("permissions", [mode, path]) => {
            let mode = mode.to_str().and_then(|mode| u32::from_str_radix(mode, 8).ok());
            Ok(fs::set_permissions(Path::new(path), mode.ok_or(Bad("arguments"))?))
        }
        ("info", [path]) => info(path),
        ("free-name", [folder, name]) => {
            value("name", fs::free_name(Path::new(folder), name))?;
            Ok(Ok(()))
        }
        ("numbered-name", [name, n]) => {
            let n = n.to_str().and_then(|n| n.parse().ok()).ok_or(Bad("arguments"))?;
            value("name", base::numbered_name(name, n))?;
            Ok(Ok(()))
        }
        ("errors", []) => {
            for errno in 1..=ERRNO_MAX {
                let kind = Kind::from_errno(errno);
                value(&errno.to_string(), format!("{} {}", kind.code(), kind.name()))?;
            }
            Ok(Ok(()))
        }
        _ => Err(Bad("arguments")),
    }
}

fn drive(args: &[OsString]) -> Result<(), Bad> {
    let mut driver = Driver::default();
    let mut trial = Trial::default();
    let mut rest = args;
    while let [option, after @ ..] = rest
        && option.as_bytes().starts_with(b"--")
    {
        match option.to_str() {
            Some("--other-disk") => trial.other_disk = true,
            Some("--flush-fails") => trial.flush_fails = true,
            Some("--plain-rename") => trial.plain_rename = true,
            Some("--step") => driver.step = true,
            _ => return Err(Bad("option")),
        }
        rest = after;
    }
    let [command, args @ ..] = rest else {
        return Err(Bad("arguments"));
    };
    let settings = Settings { home: Home::from_env(), trial };
    let done = run(command.to_str().unwrap_or_default(), args, &mut driver, &settings)?;
    if let Some(bad) = driver.bad {
        return Err(bad);
    }
    match done {
        Ok(()) => line("ok", &[]),
        Err(why) => line("failed", &[OsStr::new(why.kind.name()), OsStr::new(&why.text)]),
    }
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match drive(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Bad(what)) => {
            drop(writeln!(io::stderr(), "fileops-driver: bad {what}"));
            ExitCode::from(2)
        }
    }
}
