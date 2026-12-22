//! What is said when the windows went because of a mistake in the program.

use paranoid_ui::{App, Dialog, Program, UiError, Window, WindowId};

/// A program that only says so.
#[derive(Clone, Copy, Debug)]
pub struct Sorry;

impl Sorry {
    /// Opens the window. `jobs` are still under way.
    ///
    /// # Errors
    /// Those of the toolkit.
    pub fn new(program: &mut Program<()>, jobs: usize) -> Result<Self, UiError> {
        let text = match jobs {
            0 => "No work on files was under way.",
            _ => {
                "Work on files that was under way goes on until it is done. Where it has to ask \
                  something, it stops, and what it was making is taken away again."
            }
        };
        let heading = "Quoin's windows closed because of a mistake in Quoin";
        Dialog::new(Window::new("Quoin"), heading, text).default_button("OK", ()).open(program)?;
        Ok(Self)
    }
}

impl App for Sorry {
    type Message = ();

    fn update(
        &mut self,
        _program: &mut Program<()>,
        _from: Option<WindowId>,
        (): (),
    ) -> Result<(), UiError> {
        Ok(())
    }
}
