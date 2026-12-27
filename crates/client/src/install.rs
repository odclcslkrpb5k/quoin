//! Sending quoin-serve to a machine that doesn't have this build of it: a script for its shell, with
//! the program in it.

use std::path::Path;
use std::process::{Command, Stdio};

use base::{Error, Kind, to_shown};

use crate::Ssh;

/// A larger quoin-serve than this isn't ours.
const SERVE_MAX: usize = 32 << 20;
/// What the script says at its end.
pub(crate) const INSTALLED: &[u8] = b"QUOIN-INSTALLED";
/// Bytes in a line of base64: 76 characters, as usual.
const LINE: usize = 57;
/// Which character stands for which six bits.
const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Appends `bytes` as base64, in lines.
fn put_base64(out: &mut Vec<u8>, bytes: &[u8]) {
    let digit = |bits: u32| {
        let index = usize::try_from(bits & 63).unwrap_or_default();
        DIGITS.get(index).copied().unwrap_or(b'A')
    };
    for line in bytes.chunks(LINE) {
        for three in line.chunks(3) {
            let byte = |at: usize| u32::from(three.get(at).copied().unwrap_or_default());
            let bits = (byte(0) << 16) | (byte(1) << 8) | byte(2);
            let last = [digit(bits >> 6), digit(bits)];
            out.extend([digit(bits >> 18), digit(bits >> 12)]);
            out.push(if three.len() > 1 { last[0] } else { b'=' });
            out.push(if three.len() > 2 { last[1] } else { b'=' });
        }
        out.push(b'\n');
    }
}

fn read(serve: Option<&Path>) -> Result<Vec<u8>, Error> {
    let missing = || Error::new(Kind::NotFound, "Can't find quoin-serve next to quoin");
    let program = std::fs::read(serve.ok_or_else(missing)?).map_err(|_unreadable| missing())?;
    if program.is_empty() || program.len() > SERVE_MAX {
        let text = "The quoin-serve next to quoin isn't a usable program";
        return Err(Error::new(Kind::InvalidData, text));
    }
    Ok(program)
}

/// Refuses to send another build than ours: it would never be the one that is asked for. After an
/// update, this program may still be the old one. Read first and asked then: else it could change in
/// between. One that doesn't say what it is is found out over there.
fn check_build(ssh: &Ssh) -> Result<(), Error> {
    let said = ssh.serve.as_ref().and_then(|path| {
        let said = Command::new(path).arg("--version").stdin(Stdio::null()).output();
        said.ok().filter(|said| said.status.success())
    });
    let said = said.map(|said| to_shown(&said.stdout)).unwrap_or_default();
    match said.strip_prefix("quoin-serve ").and_then(|rest| rest.split_whitespace().next()) {
        Some(build) if build != ssh.build => {
            let text = "Quoin was updated while it ran. Close all its windows and start it again";
            Err(Error::new(Kind::Failed, text))
        }
        Some(_) | None => Ok(()),
    }
}

/// The script, for any POSIX shell. The program gets a temporary name, and its own once all of it is
/// there: if the connection breaks before, what puts it there never arrives. Nothing in the script
/// comes from anywhere but this program. ssh sees to it that nothing is changed on the way.
pub(crate) fn script(ssh: &Ssh) -> Result<Vec<u8>, Error> {
    let program = read(ssh.serve.as_deref())?;
    check_build(ssh)?;
    let (folder, build, size) = (ssh.folder_there(), &ssh.build, program.len());
    let mut script = format!(
        "set -eu\n\
         umask 077\n\
         d={folder}\n\
         mkdir -p \"$d\"\n\
         t=\"$d/.quoin-serve.$$\"\n\
         trap 'rm -f \"$t\"' EXIT\n\
         base64 -d > \"$t\" <<'QUOIN_PAYLOAD_END'\n"
    )
    .into_bytes();
    put_base64(&mut script, &program);
    // Last, builds that were installed over 30 days ago, other than this one, are deleted.
    let end = format!(
        "QUOIN_PAYLOAD_END\n\
         [ \"$(wc -c < \"$t\")\" -eq {size} ] || {{ echo 'It arrived incomplete' >&2; exit 1; }}\n\
         chmod 700 \"$t\"\n\
         mv -f \"$t\" \"$d/quoin-serve\"\n\
         trap - EXIT\n\
         find .cache/quoin/serve -mindepth 1 -maxdepth 1 -type d ! -name {build} -mtime +30 \
         -exec rm -rf {{}} + 2>/dev/null || true\n\
         echo {}\n",
        String::from_utf8_lossy(INSTALLED),
    );
    script.extend(end.into_bytes());
    Ok(script)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::io::Write as _;
    use std::process::{Command, Stdio};

    use super::{INSTALLED, SERVE_MAX, put_base64, read, script};
    use crate::Ssh;

    /// A connection may break anywhere: what is there afterwards is all of the program, or nothing.
    #[test]
    fn half_a_script_installs_nothing() {
        let home = std::env::temp_dir().join(format!("quoin-install-{}", std::process::id()));
        std::fs::create_dir(&home).unwrap();
        let program: Vec<u8> = (0..=255).cycle().take(1000).collect();
        std::fs::write(home.join("program"), &program).unwrap();
        let command = vec![OsString::from("ssh")];
        let ssh = Ssh { command, serve: Some(home.join("program")), build: "0123456789ab".into() };
        let script = script(&ssh).unwrap();
        // Everywhere in the line that puts it in its place, and here and there before and after.
        let place = script.windows(6).position(|part| part == b"mv -f ").unwrap();
        let tail = script.len().saturating_sub(900)..=script.len();
        let tail = tail.filter(|&at| at % 9 == 0 || at == script.len() || at.abs_diff(place) < 50);
        let mut times_there = 0_usize;
        for end in [0, 40, 200, 700].into_iter().chain(tail) {
            drop(std::fs::remove_dir_all(home.join(".cache")));
            let mut shell = Command::new("sh");
            shell.current_dir(&home).stdin(Stdio::piped()).stdout(Stdio::piped());
            let mut shell = shell.stderr(Stdio::null()).spawn().unwrap();
            // It may have ended already.
            drop(shell.stdin.take().unwrap().write_all(&script[..end]));
            let said = shell.wait_with_output().unwrap().stdout;
            let folder = home.join(".cache/quoin/serve/0123456789ab");
            let there = std::fs::read(folder.join("quoin-serve")).ok();
            assert!(there.is_none() || there.as_ref() == Some(&program), "cut at {end}");
            assert!(!said.starts_with(INSTALLED) || there.is_some(), "cut at {end}");
            let files = std::fs::read_dir(folder).map_or(0, Iterator::count);
            assert_eq!(files, usize::from(there.is_some()), "leftovers when cut at {end}");
            times_there = times_there.saturating_add(files);
        }
        assert!(times_there > 1, "the whole of it does install");
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn base64_is_what_others_read() {
        for (bytes, text) in [
            ("", ""),
            ("f", "Zg==\n"),
            ("fo", "Zm8=\n"),
            ("foo", "Zm9v\n"),
            ("\u{fb}\u{ff}", "w7vDvw==\n"),
        ] {
            let mut out = Vec::new();
            put_base64(&mut out, bytes.as_bytes());
            assert_eq!(String::from_utf8_lossy(&out), text);
        }
    }

    #[test]
    fn a_server_of_no_size_or_too_much_is_not_sent() {
        let path = std::env::temp_dir().join(format!("quoin-serve-size-{}", std::process::id()));
        let file = std::fs::File::create(&path).unwrap();
        for (size, is_fine) in [(0, false), (1, true), (SERVE_MAX, true), (SERVE_MAX + 1, false)] {
            file.set_len(u64::try_from(size).unwrap()).unwrap();
            assert_eq!(read(Some(&path)).is_ok(), is_fine, "{size}");
        }
        std::fs::remove_file(&path).unwrap();
        assert!(read(Some(&path)).is_err() && read(None).is_err());
    }
}
