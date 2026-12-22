//! The window that asks which application opens a file.

use std::sync::Arc;

use desktop::App;
use logic::{Item, common_type};
use paranoid_ui::{
    Button, Id, Label, List, ListRow, Program, Row, Size, Toggle, UiError, Window, WindowId,
};

use crate::message::Message;
use crate::naming::show_error;
use crate::quoin::Quoin;

/// The widest its heading gets.
const WIDTH: u16 = 360;
/// The room for the applications.
const LIST: Size = Size::new(360, 280);

/// An open window.
#[derive(Debug)]
pub(crate) struct Choosing {
    owner: WindowId,
    items: Arc<[Item]>,
    /// In the order of the list.
    apps: Vec<Arc<App>>,
    list: Id<List<Message>>,
    /// The type that they all have, with the box that makes the choice last.
    always: Option<(String, Id<Toggle<Message>>)>,
}

impl Quoin {
    /// Asks which application opens these files, and opens them with it.
    pub(crate) fn choose_app(
        &mut self,
        program: &mut Program<Message>,
        owner: WindowId,
        items: Arc<[Item]>,
    ) -> Result<(), UiError> {
        let what = match &*items {
            [] => return Ok(()),
            [item] => format!("“{}”", item.shown),
            _ => format!("{} files", items.len()),
        };
        let known = self.applications();
        let type_name = common_type(&items).map(str::to_owned);
        // First the one that opens this type now, then those that say they do, then the rest.
        let name = type_name.as_deref();
        let first = name.and_then(|name| known.default_for(name));
        let mut apps: Vec<_> = first.into_iter().collect();
        let mut add = |more: Vec<Arc<App>>| {
            for app in more {
                if !apps.iter().any(|other| other.id == app.id) {
                    apps.push(app);
                }
            }
            apps.len()
        };
        let fitting = add(name.map(|name| known.recommended_for(name)).unwrap_or_default());
        add(known.shown());
        let row = |(at, app): (usize, &Arc<App>)| {
            let row = ListRow::new(&app.name);
            if at < fitting { row.bold() } else { row }
        };
        let rows = apps.iter().enumerate().map(row).collect();
        let window = Window::new("Open With").follows(owner).modal();
        let opened = program.open(window, |ui| {
            let root = ui.root();
            ui.add(root, Label::new(format!("Open {what} with")).bold().wrap(WIDTH))?;
            let list =
                List::new().empty_text("No applications found").on_activate(|_| Message::AppChosen);
            let list = ui.add_view(root, list, LIST)?;
            ui.update_view(list, |list| list.set_rows(rows))?;
            let always = match type_name {
                Some(name) => {
                    let label = format!("Always use it for this type ({name})");
                    Some((name, ui.add(root, Toggle::check(label).letter('a'))?))
                }
                None => None,
            };
            let row = ui.add(root, Row::new())?;
            ui.add_expanding(row, Label::default())?;
            ui.add(row, Button::new("Cancel", Message::Seen).letter('c').closes())?;
            let open = ui.add(row, Button::new("Open", Message::AppChosen).letter('o'))?;
            ui.set_default(open)?;
            ui.focus(list)?;
            Ok((list, always))
        })?;
        if let Some((id, (list, always))) = opened {
            self.choosings.insert(id, Choosing { owner, items, apps, list, always });
        }
        Ok(())
    }

    pub(crate) fn app_chosen(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
    ) -> Result<(), UiError> {
        let Some(asked) = self.choosings.remove(&id) else { return Ok(()) };
        let Some(ui) = program.window(id) else { return Ok(()) };
        let selected = ui.view(asked.list)?.selected();
        let always = match &asked.always {
            Some((name, always)) => Some((name, ui.get(*always)?.is_on())),
            None => None,
        };
        program.close(id);
        let Some(app) = selected.and_then(|at| asked.apps.get(at)) else { return Ok(()) };
        Self::launch(program, asked.owner, Arc::clone(app), Arc::clone(&asked.items));
        // Chosen once, it is among those that are offered for the type.
        let Some((name, is_default)) = always else { return Ok(()) };
        match self.applications().choose(app, name, is_default) {
            Err(error) if is_default => {
                show_error(program, asked.owner, "Couldn't make it the default", &error.text)
            }
            // It opens all the same.
            Ok(()) | Err(_) => Ok(()),
        }
    }
}
