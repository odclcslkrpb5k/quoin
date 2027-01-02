//! What Quoin decides without asking the system for anything: how names sort, where a place is and
//! what a typed one means, which type a file has, what a command template runs, and what the
//! clipboard's text says. Pure: the time, the environment and the current folder are arguments.

mod app_image;
mod clipboard;
mod command;
mod config;
mod item;
mod key_file;
mod menu;
mod moved_tab;
mod place;
mod selects;
mod sort;
mod ssh_config;
mod types;
mod uri;
mod views;
mod words;

pub use app_image::{APP_ANSWER_MAX, APP_ICON_MAX, AppAbout, Pixels, is_app_image};
pub use clipboard::{
    CLIPBOARD_MAX, Clip, Pick, clip_url, extension_for, format_gnome, format_places, format_text,
    format_uri_list, name_for_url, parse_gnome, parse_places, parse_uri_list, pick_target,
};
pub use command::{Command, Placeholder};
pub use config::{Action, CONFIG_MAX, Config, SortBy};
pub use item::{Item, ItemKind, Opening};
pub use key_file::KeyFile;
pub use menu::{MenuEntry, MenuOn, common_type, menu_entries};
pub use moved_tab::{HISTORY_MAX, MovedDocument, MovedTab, format_moved_tab, parse_moved_tab};
pub use place::{Address, Host, Place, Start};
pub use selects::{Select, parse_selects};
pub use sort::{natural_compare, natural_start, sort_key};
pub use ssh_config::ssh_hosts;
pub use types::{EXTENSION_MAX, TypeId, TypeTable, TypeTableBuilder};
pub use uri::{file_path, to_file_uri as file_uri, unescape_all as unescape};
pub use views::{ViewKind, Views};
pub use words::split_words;
