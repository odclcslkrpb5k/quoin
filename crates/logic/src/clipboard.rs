//! What the clipboard and a drag say, in the formats that file managers share, and Quoin's own.
//! What is read here may come from any program.

use std::ffi::OsString;
use std::net::Ipv6Addr;
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::PathBuf;

use base::to_name;

use crate::place::{Host, Place};
use crate::uri::{escape, from_file_uri, has_whole_escapes, to_file_uri, unescape};

/// The most text that is read, in bytes.
pub const CLIPBOARD_MAX: usize = 16 << 20;
/// The longest URL that is offered for a download, in bytes.
const URL_MAX: usize = 8192;
/// The longest name that a download gets from its URL, in bytes.
const URL_NAME_MAX: usize = 200;

/// Files that were cut or copied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clip<T> {
    pub is_cut: bool,
    pub items: Vec<T>,
}

impl<T> Clip<T> {
    fn nothing() -> Self {
        Self { is_cut: false, items: Vec::new() }
    }
}

fn verb(is_cut: bool) -> &'static str {
    if is_cut { "cut" } else { "copy" }
}

/// `x-special/gnome-copied-files`: "copy" or "cut", then a URI in each line.
#[must_use]
pub fn format_gnome(clip: &Clip<PathBuf>) -> String {
    let mut out = verb(clip.is_cut).to_owned();
    for path in &clip.items {
        out.push('\n');
        out.push_str(&to_file_uri(path));
    }
    out
}

/// `text/uri-list`: URIs, each ending its line.
#[must_use]
pub fn format_uri_list(paths: &[PathBuf]) -> String {
    paths.iter().map(|path| to_file_uri(path) + "\r\n").collect()
}

/// Paths for people, one in each line.
#[must_use]
pub fn format_text(paths: &[PathBuf]) -> String {
    let shown: Vec<_> = paths.iter().map(|path| to_name(path.as_os_str().as_bytes())).collect();
    shown.join("\n")
}

/// The lines before any NUL; none if it is too much.
fn lines(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let data = if data.len() > CLIPBOARD_MAX { &b""[..] } else { data };
    let text = data.split(|&byte| byte == 0).next().unwrap_or_default();
    text.split(|&byte| byte == b'\n')
}

/// The file here that a line names. Another machine's isn't one.
fn local_file(line: &[u8]) -> Option<PathBuf> {
    let (host, path) = from_file_uri(line)?;
    (host.is_empty() || host == b"localhost").then_some(path)
}

/// The files in a `text/uri-list`. What isn't one is left out.
#[must_use]
pub fn parse_uri_list(data: &[u8]) -> Vec<PathBuf> {
    lines(data).map(<[u8]>::trim_ascii).filter_map(local_file).collect()
}

/// The files in `x-special/gnome-copied-files`. What isn't one is left out.
#[must_use]
pub fn parse_gnome(data: &[u8]) -> Clip<PathBuf> {
    let is_cut = lines(data).next().is_some_and(|first| first.trim_ascii() == b"cut");
    Clip { is_cut, items: parse_uri_list(data) }
}

/// `x-special/quoin-locations`, between Quoin's windows only: "copy" or "cut", then in each line
/// the machine (nothing for this one), a tab and the path, both escaped.
#[must_use]
pub fn format_places(clip: &Clip<Place>) -> String {
    let mut out = verb(clip.is_cut).to_owned();
    for place in &clip.items {
        out.push('\n');
        out.push_str(&place_line(place));
    }
    out
}

pub(crate) fn place_line(place: &Place) -> String {
    let host = place.host().map_or("", Host::as_str);
    format!("{}\t{}", escape(host.as_bytes(), b"/"), escape(place.path_there(), b"/"))
}

pub(crate) fn line_place(line: &[u8]) -> Option<Place> {
    let (host, path) = line.split_at_checked(line.iter().position(|&byte| byte == b'\t')?)?;
    let host = unescape(host, b"")?;
    let path = PathBuf::from(OsString::from_vec(unescape(path.strip_prefix(b"\t")?, b"")?));
    if host.is_empty() {
        Place::here(&path)
    } else {
        Place::there(&Host::new(str::from_utf8(&host).ok()?)?, &path)
    }
}

/// What `format_places` wrote. Lines that aren't right are left out.
#[must_use]
pub fn parse_places(data: &[u8]) -> Clip<Place> {
    let mut lines = lines(data);
    let is_cut = match lines.next() {
        Some(b"cut") => true,
        Some(b"copy") => false,
        Some(_) | None => return Clip::nothing(),
    };
    Clip { is_cut, items: lines.filter_map(line_place).collect() }
}

/// Of what isn't files, the format to save as a new one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick<'a> {
    /// These bytes, as they are.
    Media(&'a str),
    /// Text, which is to become UTF-8.
    Text(&'a str),
}

/// Pictures, the best first.
const PICTURES: [&str; 8] = [
    "image/png",
    "image/jpeg",
    "image/webp",
    "image/gif",
    "image/svg+xml",
    "image/avif",
    "image/bmp",
    "image/tiff",
];
/// Other kinds that are worth more than text, the best first.
const MEDIA: [&str; 3] = ["image/", "audio/", "video/"];
/// Text, the best first.
const TEXTS: [&str; 5] =
    ["UTF8_STRING", "text/plain;charset=utf-8", "text/plain", "STRING", "TEXT"];

/// The best of the formats offered: a picture, other media, or text.
#[must_use]
pub fn pick_target<'a>(targets: &[&'a str]) -> Option<Pick<'a>> {
    let find = |wanted: &str| targets.iter().find(|target| target.eq_ignore_ascii_case(wanted));
    let starts = |start: &str| {
        targets.iter().find(|target| {
            target.len() > start.len()
                && target.get(..start.len()).is_some_and(|its| its.eq_ignore_ascii_case(start))
        })
    };
    let media = PICTURES
        .iter()
        .find_map(|name| find(name))
        .or_else(|| MEDIA.iter().find_map(|start| starts(start)))
        .or_else(|| find("application/pdf"));
    let text = || TEXTS.iter().find_map(|name| find(name)).map(|target| Pick::Text(target));
    media.map(|target| Pick::Media(target)).or_else(text)
}

/// An http or https URL's machine and path.
fn web_parts(url: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    if !["http", "https"].iter().any(|known| scheme.eq_ignore_ascii_case(known)) {
        return None;
    }
    let end = rest.find(['?', '#']).unwrap_or(rest.len());
    let rest = rest.get(..end)?;
    let (machine, path) = rest.split_at_checked(rest.find('/').unwrap_or(rest.len()))?;
    Some((machine, path))
}

/// The machine's name without who asks and at which port; None if it can't be one.
fn web_host(machine: &str) -> Option<&str> {
    let host = machine.rsplit_once('@').map_or(machine, |(_, host)| host);
    let (host, port) = if let Some(inside) = host.strip_prefix('[') {
        let (address, port) = inside.split_once(']')?;
        // Without the name of the network that it is on, such as "%25eth0".
        let _is_one: Ipv6Addr = address.split('%').next()?.parse().ok()?;
        (address, port)
    } else {
        host.split_at_checked(host.find(':').unwrap_or(host.len()))?
    };
    let is_port = |port: &str| {
        port.is_empty()
            || (port.bytes().all(|byte| byte.is_ascii_digit()) && port.parse::<u16>().is_ok())
    };
    let is_right = port.strip_prefix(':').map_or(port.is_empty(), is_port);
    let is_name = unescape(host.as_bytes(), b"").is_some_and(|name| str::from_utf8(&name).is_ok());
    (is_right && is_name && !host.is_empty() && !host.contains(['[', ']'])).then_some(host)
}

/// The text as one URL of the web, or None if it is anything else.
#[must_use]
pub fn clip_url(text: &[u8]) -> Option<&str> {
    if text.len() > URL_MAX {
        return None;
    }
    let url = str::from_utf8(text).ok()?.trim_ascii();
    if url.bytes().any(|byte| byte.is_ascii_control() || byte == b' ') {
        return None;
    }
    if !has_whole_escapes(url) {
        return None;
    }
    let (machine, _) = web_parts(url)?;
    web_host(machine).map(|_| url)
}

/// What to call what `url` fetches: the end of its path if that is a sensible name.
#[must_use]
pub fn name_for_url(url: &str) -> String {
    let sensible = |name: &String| {
        !matches!(name.as_str(), "" | "." | "..")
            && name.len() <= URL_NAME_MAX
            && !name.bytes().any(|byte| byte.is_ascii_control())
    };
    web_parts(url)
        .and_then(|(_, path)| path.trim_end_matches('/').rsplit('/').next())
        .and_then(|last| unescape(last.as_bytes(), b"/"))
        .and_then(|name| String::from_utf8(name).ok())
        .filter(sensible)
        .unwrap_or_else(|| "download".to_owned())
}

/// The usual extension of a type of content, or nothing.
#[must_use]
pub fn extension_for(content: &str) -> &'static str {
    match content.to_ascii_lowercase().as_str() {
        "image/png" => ".png",
        "image/jpeg" => ".jpg",
        "image/webp" => ".webp",
        "image/gif" => ".gif",
        "image/svg+xml" => ".svg",
        "image/avif" => ".avif",
        "image/bmp" => ".bmp",
        "image/tiff" => ".tiff",
        "image/x-icon" => ".ico",
        "application/pdf" => ".pdf",
        "audio/mpeg" => ".mp3",
        "audio/ogg" => ".ogg",
        "audio/wav" | "audio/x-wav" => ".wav",
        "audio/flac" => ".flac",
        "video/mp4" => ".mp4",
        "video/webm" => ".webm",
        "text/plain" => ".txt",
        _ => "",
    }
}
