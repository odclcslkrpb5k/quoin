//! The windows of jobs: how far they are, what they ask, and what went wrong. A job's windows stay
//! when the one that it was started from is closed.

use std::ffi::OsString;
use std::sync::Arc;
use std::time::Duration;

use base::{Choice, Kind};
use client::{Done, Report, Task};
use logic::{Item, Place};
use paranoid_ui::{
    Button, Id, KeepAlive, Label, Moment, Program, Progress, Row, Toggle, Ui, UiError, Window,
    WindowId,
};
use proto::Question;

use crate::message::Message;
use crate::naming::show_error;
use crate::quoin::Quoin;
use crate::underway::{JobId, SLOW};
use crate::words::{asking, count, into, verb};

/// How wide the windows are, and their text.
const WIDTH: u16 = 420;

/// Names work on files that has windows of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Work {
    Job(JobId),
    /// Sends back what was saved in this copy. [`client::Edits`] does that.
    Upload(u64),
}

/// How far a job is.
#[derive(Clone, Debug, Default)]
struct Far {
    done: u64,
    /// 0 while it isn't known.
    total: u64,
    current: OsString,
}

#[derive(Clone, Copy, Debug)]
struct Bar {
    window: WindowId,
    progress: Id<Progress>,
    current: Id<Label>,
}

impl Bar {
    fn show(self, ui: &mut Ui<Message>, far: &Far) -> Result<(), UiError> {
        if far.total == 0 {
            ui.set_busy(self.progress)?;
        } else {
            ui.set_progress(self.progress, far.done, far.total)?;
        }
        ui.set_text(self.current, &base::to_shown(far.current.as_encoded_bytes()))
    }
}

/// A job that is under way, and its windows.
#[derive(Debug)]
pub(crate) struct Shown {
    /// The window that it was started from; for an upload any, if there is one.
    owner: Option<WindowId>,
    since: Duration,
    verb: &'static str,
    count: usize,
    /// Where it makes something.
    into: Option<Place>,
    /// What it moves, if that was cut.
    cut: Option<Arc<[Place]>>,
    /// What the user did to start it: its first window answers that.
    moment: Option<Moment>,
    far: Far,
    progress: Option<Bar>,
    /// What it asks, with the box for "all of them".
    question: Option<(WindowId, Option<Id<Toggle<Message>>>)>,
    /// It has no windows: nobody is asked, and it ends instead.
    is_quiet: bool,
    /// The program doesn't end before it.
    _keep: KeepAlive,
}

impl Quoin {
    /// Starts a job. `cut`: it moves these, which were cut.
    pub(crate) fn start_job(
        &mut self,
        program: &mut Program<Message>,
        owner: WindowId,
        task: Task,
        cut: Option<Arc<[Place]>>,
    ) -> Work {
        let shown = Shown {
            owner: Some(owner),
            since: self.setup.clock.now(),
            verb: verb(&task),
            count: count(&task),
            into: into(&task),
            cut,
            moment: program.moment(),
            far: Far::default(),
            progress: None,
            question: None,
            is_quiet: false,
            _keep: program.keep_alive(),
        };
        let (proxy, slow) = (program.proxy(), program.proxy());
        let id = self.setup.underway.start(
            &self.tools,
            task,
            move |id, report| proxy.send(Message::Job(Work::Job(id), Arc::new(report))).is_ok(),
            // If the program has ended, there is nobody to show it to.
            move |id| drop(slow.send(Message::JobIsSlow(Work::Job(id)))),
        );
        self.jobs.insert(Work::Job(id), shown);
        Work::Job(id)
    }

    /// This job is to have no windows.
    pub(crate) fn keep_quiet(&mut self, work: Work) {
        if let Some(job) = self.jobs.get_mut(&work) {
            job.is_quiet = true;
        }
    }

    /// Something is sent back: it has windows like any other work, from the first word of it on.
    pub(crate) fn note_upload(&mut self, program: &mut Program<Message>, work: Work) {
        let owner = self.some_window();
        self.jobs.entry(work).or_insert_with(|| Shown {
            owner,
            since: self.setup.clock.now(),
            verb: "Uploading",
            count: 1,
            into: None,
            cut: None,
            moment: None,
            far: Far::default(),
            progress: None,
            question: None,
            is_quiet: false,
            _keep: program.keep_alive(),
        });
    }

    /// Shows how far a job is, in a window of its own.
    pub(crate) fn show_job(
        &mut self,
        program: &mut Program<Message>,
        id: Work,
    ) -> Result<(), UiError> {
        let Some(job) =
            self.jobs.get_mut(&id).filter(|job| job.progress.is_none() && !job.is_quiet)
        else {
            return Ok(());
        };
        let what = if job.count == 1 { "item" } else { "items" };
        let heading = format!("{} {} {what}…", job.verb, job.count);
        let mut window = Window::new(job.verb)
            .fixed()
            .on_close(Message::CancelJob(id))
            .answers(job.moment.take());
        if let Some(owner) = job.owner {
            window = window.belongs_to(owner);
        }
        let far = job.far.clone();
        let opened = program.open(window, |ui| {
            let root = ui.root();
            ui.add(root, Label::new(heading).wrap(WIDTH))?;
            let progress = ui.add(root, Progress::busy())?;
            let current = ui.add(root, Label::default().shortened(WIDTH))?;
            let row = ui.add(root, Row::new())?;
            // It is as wide as that, whatever the name of the current file is.
            ui.add_expanding(row, Label::default())?;
            ui.add(row, Button::new("Cancel", Message::CancelJob(id)).letter('c'))?;
            Ok((progress, current))
        })?;
        let Some((window, (progress, current))) = opened else { return Ok(()) };
        let bar = Bar { window, progress, current };
        job.progress = Some(bar);
        program.window(window).map_or(Ok(()), |ui| bar.show(ui, &far))
    }

    /// A job says something.
    pub(crate) fn job_says(
        &mut self,
        program: &mut Program<Message>,
        id: Work,
        report: &Report,
    ) -> Result<(), UiError> {
        match report {
            Report::Progress { done, total, current } => {
                let Some(job) = self.jobs.get_mut(&id) else { return Ok(()) };
                job.far = Far { done: *done, total: *total, current: current.clone() };
                let Some(bar) = job.progress else {
                    let is_slow = self.setup.clock.now().saturating_sub(job.since) >= SLOW;
                    return if is_slow { self.show_job(program, id) } else { Ok(()) };
                };
                program.window(bar.window).map_or(Ok(()), |ui| bar.show(ui, &job.far))
            }
            Report::Question(question) => self.show_question(program, id, question),
            Report::Finished(done, result) => {
                let Some(job) = self.jobs.remove(&id) else { return Ok(()) };
                if let Some(bar) = job.progress {
                    // Its question goes with it.
                    program.close(bar.window);
                }
                self.show_done(program, &job, done)?;
                self.fetched(program, id, done)?;
                self.dragged_fetched(program, id, done)?;
                self.forget_unwanted(id);
                // Well or not: it shows what the file has now.
                if let Some(owner) = job.owner {
                    self.read_properties(program, owner);
                }
                match result {
                    Ok(()) => {
                        if let (Some(what), Some(owner)) = (job.cut, job.owner) {
                            Self::ask_moved(program, owner, what);
                        }
                        Ok(())
                    }
                    Err(error) if error.kind == Kind::Cancelled || job.is_quiet => Ok(()),
                    Err(error) => {
                        let heading = format!("{} failed", job.verb);
                        show_error(program, job.owner, &heading, &error.text)
                    }
                }
            }
        }
    }

    /// Selects what a job made, in every tab that shows where it is.
    fn show_done(
        &mut self,
        program: &mut Program<Message>,
        job: &Shown,
        done: &Done,
    ) -> Result<(), UiError> {
        let Some(owner) = job.owner else { return Ok(()) };
        let (Some(window), Some(ui)) = (self.windows.get(&owner), program.window(owner)) else {
            return Ok(());
        };
        if done.created.is_empty() {
            return Ok(());
        }
        for tab in window.tabs.iter().filter(|tab| Some(&tab.place) == job.into.as_ref()) {
            let names = done.created.clone();
            ui.update_view(tab.files, |files| {
                files.change(|view, now| view.select_names(names, now))
            })?;
        }
        self.windows.get_mut(&owner).map_or(Ok(()), |window| window.show_status(ui))
    }

    fn show_question(
        &mut self,
        program: &mut Program<Message>,
        id: Work,
        question: &Question,
    ) -> Result<(), UiError> {
        if self.jobs.get(&id).is_some_and(|job| job.is_quiet) {
            self.cancel_job(id);
            return Ok(());
        }
        self.show_job(program, id)?;
        let Some(job) = self.jobs.get_mut(&id) else { return Ok(()) };
        let Some(bar) = job.progress else { return Ok(()) };
        let asking = asking(question);
        let window = Window::new(job.verb)
            .follows(bar.window)
            .modal()
            .fixed()
            .on_close(Message::AnswerJob(id, Choice::Cancel));
        let opened = program.open(window, |ui| {
            let root = ui.root();
            ui.add(root, Label::new(asking.heading).bold().wrap(WIDTH))?;
            ui.add(root, Label::new(asking.text).wrap(WIDTH))?;
            let for_all = if asking.can_be_for_all {
                Some(ui.add(root, Toggle::check("Apply to all").letter('a'))?)
            } else {
                None
            };
            let row = ui.add(root, Row::new())?;
            ui.add_expanding(row, Label::default())?;
            for (label, letter, choice) in asking.buttons {
                let button = Button::new(label, Message::AnswerJob(id, choice)).letter(letter);
                let button = ui.add(row, button)?;
                if choice == asking.default {
                    ui.set_default(button)?;
                    ui.focus(button)?;
                }
            }
            Ok(for_all)
        })?;
        if let Some((window, for_all)) = opened {
            job.question = Some((window, for_all));
            program.demand_attention(window);
        }
        Ok(())
    }

    /// The user has answered a job's question, or closed its window.
    pub(crate) fn answer_job(
        &mut self,
        program: &mut Program<Message>,
        id: Work,
        choice: Choice,
    ) -> Result<(), UiError> {
        let question = self.jobs.get_mut(&id).and_then(|job| job.question.take());
        // Answered already: a second click came before the window was gone.
        let Some((window, for_all)) = question else { return Ok(()) };
        let for_all = match (program.window(window), for_all) {
            (Some(ui), Some(for_all)) => ui.get(for_all)?.is_on(),
            _ => false,
        };
        program.close(window);
        if choice == Choice::Cancel {
            self.cancel_job(id);
            return Ok(());
        }
        match id {
            Work::Job(id) => self.setup.underway.answer(id, choice, for_all),
            Work::Upload(id) => {
                if let Some(edits) = &self.editing.edits {
                    edits.answer(id, choice);
                }
            }
        }
        Ok(())
    }

    /// Has it end as soon as it can.
    pub(crate) fn cancel_job(&self, id: Work) {
        match id {
            Work::Job(id) => self.setup.underway.cancel(id),
            Work::Upload(id) => {
                if let Some(edits) = &self.editing.edits {
                    edits.cancel(id);
                }
            }
        }
    }

    pub(crate) fn trash(&mut self, program: &mut Program<Message>, id: WindowId, items: &[Item]) {
        if items.is_empty() {
            return;
        }
        let what = items.iter().map(|item| item.place.clone()).collect();
        self.start_job(program, id, Task::Trash(what), None);
    }

    /// Lets all of them be run, unless all can be already: then none.
    pub(crate) fn toggle_executable(
        &mut self,
        program: &mut Program<Message>,
        id: WindowId,
        items: &[Item],
    ) {
        let what = items.iter().map(|item| item.place.clone()).collect();
        let executable = !items.iter().all(Item::is_executable);
        self.start_job(program, id, Task::SetExecutable { what, executable }, None);
    }
}
