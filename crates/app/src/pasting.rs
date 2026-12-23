//! The clipboard: files that go on it, and what is pasted from it.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

use client::{Pasted, Task};
use logic::{
    Clip, Item, Pick, Place, clip_url, extension_for, format_gnome, format_places, format_text,
    format_uri_list, name_for_url, parse_gnome, parse_places, parse_uri_list, pick_target,
};
use paranoid_ui::{Got, Offer, Program, UiError, Want, WindowId};

use crate::message::{Asked, Message};
use crate::naming::Act;
use crate::quoin::Quoin;

/// Files as file managers copy them, with whether they are cut.
const GNOME: &str = "x-special/gnome-copied-files";
/// Files as everybody else does.
pub(crate) const URIS: &str = "text/uri-list";
/// From Quoin to Quoin: files of other machines too.
pub(crate) const PLACES: &str = "x-special/quoin-locations";

/// The text for files: their paths, as `host:/path` where they are on another machine.
pub(crate) fn paths_text(places: &[Place]) -> String {
    let paths: Option<Vec<_>> =
        places.iter().map(|place| place.as_local().map(ToOwned::to_owned)).collect();
    if let Some(paths) = paths {
        return format_text(&paths);
    }
    let shown: Vec<String> = places.iter().map(Place::to_string).collect();
    shown.join("\n")
}

/// Files for the clipboard, in every format that they can be had in.
fn offer(items: &[Item], is_cut: bool) -> Offer {
    let places: Vec<Place> = items.iter().map(|item| item.place.clone()).collect();
    let text = paths_text(&places);
    let places = Clip { is_cut, items: places };
    let paths: Option<Vec<_>> =
        items.iter().map(|item| item.place.as_local().map(ToOwned::to_owned)).collect();
    let mut offer = Offer::new().format(PLACES, move || format_places(&places).into_bytes());
    if let Some(paths) = paths {
        let uris = format_uri_list(&paths);
        let gnome = Clip { is_cut, items: paths };
        offer = offer
            .format(GNOME, move || format_gnome(&gnome).into_bytes())
            .format(URIS, move || uris.clone().into_bytes());
    }
    offer.text(text)
}

/// The files that somebody copied, cut or dropped.
pub(crate) fn files(got: &Got) -> Clip<Place> {
    let here = |clip: Clip<PathBuf>| Clip {
        is_cut: clip.is_cut,
        items: clip.items.iter().filter_map(|path| Place::here(path)).collect(),
    };
    match got {
        Got::Data { format, bytes } => match format.as_str() {
            PLACES => parse_places(bytes),
            GNOME => here(parse_gnome(bytes)),
            _ => here(Clip { is_cut: false, items: parse_uri_list(bytes) }),
        },
        Got::Nothing | Got::Formats(_) => Clip { is_cut: false, items: Vec::new() },
    }
}

/// What a new file is made of, with a name for it. None if there is nothing.
fn content(got: Got) -> Option<(Pasted, OsString)> {
    let at_url = |url: &str| (Pasted::Url(url.to_owned()), name_for_url(url).into());
    if let Got::Data { format, bytes } = &got
        && format == URIS
    {
        // Browsers have the address of a picture or a link here.
        return bytes.split(|&byte| byte == b'\n').find_map(clip_url).map(at_url);
    }
    if let Some(text) = got.text().filter(|text| !text.is_empty()) {
        return Some(match clip_url(text.as_bytes()) {
            Some(url) => at_url(url),
            None => (Pasted::Bytes(text.into_bytes().into()), "Pasted text.txt".into()),
        });
    }
    let Got::Data { format, bytes } = got else { return None };
    let what = if format.starts_with("image/") { "Pasted image" } else { "Pasted file" };
    let name = format!("{what}{}", extension_for(&format));
    (!bytes.is_empty()).then(|| (Pasted::Bytes(bytes.into()), name.into()))
}

impl Quoin {
    pub(crate) fn copy(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        items: &[Item],
        is_cut: bool,
    ) -> Result<(), UiError> {
        let Some(ui) = program.window(id).filter(|_| !items.is_empty()) else { return Ok(()) };
        ui.copy(offer(items, is_cut));
        let (count, what) = (items.len(), if items.len() == 1 { "item" } else { "items" });
        let done = if is_cut { "cut" } else { "copied" };
        self.say(program, id, format!("{count} {what} {done}"))
    }

    pub(crate) fn copy_paths(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        items: &[Item],
    ) -> Result<(), UiError> {
        let Some(ui) = program.window(id) else { return Ok(()) };
        let places: Vec<Place> = items.iter().map(|item| item.place.clone()).collect();
        ui.copy(Offer::new().text(paths_text(&places)));
        let many = items.len();
        let said = if many == 1 { "Path copied".into() } else { format!("{many} paths copied") };
        self.say(program, id, said)
    }

    /// Pastes what is on the clipboard: files into the folder, anything else as a new file there.
    pub(crate) fn paste(program: &mut Program<Message>, id: WindowId, into: &Place) {
        let formats = [PLACES, GNOME, URIS].map(str::to_owned).to_vec();
        Self::read(program, id, into.clone(), Asked::Files, Want::FirstOf(formats));
    }

    fn read(program: &mut Program<Message>, id: WindowId, into: Place, asked: Asked, want: Want) {
        if let Some(ui) = program.window(id) {
            ui.paste(want, move |got| Message::Pasted { into, asked, got });
        }
    }

    /// The clipboard has answered.
    pub(crate) fn pasted(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        into: Place,
        asked: Asked,
        got: Got,
    ) -> Result<(), UiError> {
        match asked {
            Asked::Files => {
                let Clip { is_cut, items: what } = files(&got);
                if what.is_empty() {
                    // Perhaps something to be a new file: a picture, a URL, text.
                    Self::read(program, id, into, Asked::Formats, Want::Formats);
                    return Ok(());
                }
                let cut = is_cut.then(|| Arc::from(what.as_slice()));
                let task =
                    if is_cut { Task::Move { what, into } } else { Task::Copy { what, into } };
                self.start_job(program, id, task, cut);
                Ok(())
            }
            Asked::Formats => {
                let formats = if let Got::Formats(formats) = got { formats } else { Vec::new() };
                let formats: Vec<&str> = formats.iter().map(String::as_str).collect();
                let want = match pick_target(&formats) {
                    Some(Pick::Media(format)) => Want::FirstOf(vec![format.to_owned()]),
                    Some(Pick::Text(_)) => Want::text(),
                    None => return self.say(program, id, "Nothing to paste"),
                };
                Self::read(program, id, into, Asked::Content, want);
                Ok(())
            }
            Asked::Content => self.make_new(program, id, into, got, "Nothing to paste"),
        }
    }

    /// Makes a new file of what somebody copied or dropped, once the user has named it. `otherwise`:
    /// what to say if nothing can be made of it.
    pub(crate) fn make_new(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        into: Place,
        got: Got,
        otherwise: &str,
    ) -> Result<(), UiError> {
        match content(got) {
            Some((what, name)) => {
                let name = self.free_name(program, id, &into, name)?;
                self.ask_name(program, id, Act::Save(what), into, &name)
            }
            None => self.say(program, id, otherwise),
        }
    }

    /// Files that were cut have been moved: takes them off the clipboard, if they still are what is
    /// on it.
    pub(crate) fn ask_moved(program: &mut Program<Message>, id: WindowId, what: Arc<[Place]>) {
        if let Some(ui) = program.window(id) {
            ui.paste(Want::FirstOf(vec![PLACES.to_owned()]), |got| Message::Moved { what, got });
        }
    }

    pub(crate) fn forget_moved(
        program: &mut Program<Message>,
        id: WindowId,
        what: &[Place],
        got: &Got,
    ) {
        let on_it = files(got);
        if let Some(ui) = program.window(id).filter(|_| on_it.is_cut && on_it.items == what) {
            ui.copy(Offer::new());
        }
    }
}
