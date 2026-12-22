//! The file view without its window: a folder's rows in order, where each is drawn, what is
//! selected, and what keys and clicks do. Pure: it is given the time, the room and a way to measure
//! names, and says what follows. The application draws it and passes events on.

mod folder;
mod grid;
mod names;
mod row;
mod shown;

pub use folder::{Changed, Folder, Handle, State};
pub use grid::{Mode, Place, Sizes, Style};
pub use row::{Row, Update};
pub use shown::{Did, DropOn, FileView, Held, Item, Key, Scroll, Selecting, Step};
