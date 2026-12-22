//! Downloading, by a program of its own: `curl`. What a web server sends is never read by Quoin.

use std::ffi::OsString;
use std::path::Path;

use base::{Error, Kind};

/// Everything but where to and where from. "-q" has to be first: no `~/.curlrc`.
const ARGUMENTS: [&str; 19] = [
    "curl",
    "-q",
    "--silent",
    "--show-error",
    "--fail",
    "--location",
    "--max-redirs",
    "10",
    "--proto",
    "=http,https",
    "--proto-redir",
    "=http,https",
    "--connect-timeout",
    "30",
    // Given up when nothing comes for a minute, however long it takes otherwise.
    "--speed-limit",
    "1",
    "--speed-time",
    "60",
    "--globoff",
];

/// Downloads `url` as the new file `path`, which may be there in part when it fails. Every now and then, `goes_on` is told how many bytes there
/// are, and says whether to go on.
///
/// # Errors
/// What curl says, `NotFound` when there is no curl, or `Cancelled`.
pub(crate) fn download(
    url: &str,
    path: &Path,
    goes_on: &mut dyn FnMut(u64) -> bool,
) -> Result<(), Error> {
    let mut command: Vec<OsString> = ARGUMENTS.iter().map(OsString::from).collect();
    // By its name, so that it can't be read as an option.
    command.extend(["--output".into(), path.into(), "--url".into(), url.into()]);
    let folder = path.parent().unwrap_or(path);
    let result = programs::run(&command, folder, &mut || {
        !goes_on(path.metadata().map_or(0, |file| file.len()))
    });
    result.map_err(|why| {
        if why.kind == Kind::NotFound {
            Error::new(Kind::NotFound, "Downloading needs curl, which isn't installed")
        } else if why.kind == Kind::Failed {
            Error::new(Kind::Failed, words(&why.text))
        } else {
            why
        }
    })
}

/// "curl: (22) The requested URL returned error: 404" without what comes before the words.
fn words(text: &str) -> &str {
    let line = text.lines().last().unwrap_or(text);
    let words = line.strip_prefix("curl: (").and_then(|rest| rest.split_once(") "));
    words.map_or(line, |(_, words)| words)
}
