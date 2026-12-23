//! The jobs that are under way. They belong to `main` and not to the windows: if those fail, work on
//! files is still finished.

use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use base::{Choice, lock};
use client::{Job, Report, Task, Tools};

/// After how long a job is slow: one that is done by then needs no window.
pub(crate) const SLOW: Duration = Duration::from_millis(500);

/// Names a job.
pub type JobId = u64;

#[derive(Debug, Default)]
struct Entry {
    /// None until it has been started.
    job: Option<Job>,
    is_asking: bool,
    /// It is to end as soon as it can.
    is_cancelled: bool,
}

#[derive(Debug, Default)]
struct Jobs {
    entries: BTreeMap<JobId, Entry>,
    last: JobId,
    /// There is nobody left to answer a question.
    is_alone: bool,
}

#[derive(Debug, Default)]
struct Shared {
    jobs: Mutex<Jobs>,
    has_ended: Condvar,
}

/// All jobs of this program. A copy is the same.
#[derive(Clone, Debug, Default)]
pub struct Underway(Arc<Shared>);

impl Underway {
    /// Starts a job. `tell` hears of it on the job's thread, and says whether anybody listens.
    /// `slow` is told if it takes a while.
    pub fn start(
        &self,
        tools: &Tools,
        task: Task,
        tell: impl Fn(JobId, Report) -> bool + Send + Sync + 'static,
        slow: impl FnOnce(JobId) + Send + 'static,
    ) -> JobId {
        let id = {
            let mut jobs = lock(&self.0.jobs);
            jobs.last = jobs.last.saturating_add(1);
            let id = jobs.last;
            jobs.entries.insert(id, Entry::default());
            id
        };
        let us = self.clone();
        // Without a thread for this there is none for the job either, and that fails at once.
        drop(thread::Builder::new().name("job-slow".to_owned()).spawn(move || {
            if us.lasts(id) {
                slow(id);
            }
        }));
        let us = self.clone();
        let job = Job::start(tools, task, move |report| {
            let asks = matches!(report, Report::Question(_));
            let is_last = matches!(report, Report::Finished(..));
            if asks {
                us.asks(id, true);
            }
            let is_heard = tell(id, report);
            if asks && !is_heard {
                us.cancel(id);
            }
            if is_last {
                lock(&us.0.jobs).entries.remove(&id);
                us.0.has_ended.notify_all();
            }
        });
        let mut jobs = lock(&self.0.jobs);
        // It may have ended already.
        if let Some(entry) = jobs.entries.get_mut(&id) {
            if entry.is_cancelled {
                job.cancel();
            }
            entry.job = Some(job);
        }
        id
    }

    /// Waits for as long as a job may take without being slow. Is it still there?
    fn lasts(&self, id: JobId) -> bool {
        let is_there = |jobs: &mut Jobs| jobs.entries.contains_key(&id);
        let jobs = lock(&self.0.jobs);
        let waited = self.0.has_ended.wait_timeout_while(jobs, SLOW, is_there);
        let (jobs, _) = waited.unwrap_or_else(PoisonError::into_inner);
        jobs.entries.contains_key(&id)
    }

    fn asks(&self, id: JobId, is_asking: bool) {
        let mut jobs = lock(&self.0.jobs);
        let is_alone = jobs.is_alone;
        if let Some(entry) = jobs.entries.get_mut(&id) {
            entry.is_asking = is_asking;
            if is_asking && is_alone {
                entry.cancel();
            }
        }
    }

    /// Answers a job's question. `for_all`: every later one like it, too.
    pub fn answer(&self, id: JobId, choice: Choice, for_all: bool) {
        self.asks(id, false);
        if let Some(job) = lock(&self.0.jobs).entries.get(&id).and_then(|entry| entry.job.as_ref())
        {
            job.answer(choice, for_all);
        }
    }

    pub fn cancel(&self, id: JobId) {
        if let Some(entry) = lock(&self.0.jobs).entries.get_mut(&id) {
            entry.cancel();
        }
    }

    /// The windows are gone: nobody will answer a question any more. What asks one ends, and the rest
    /// goes on.
    pub fn leave_alone(&self) {
        let mut jobs = lock(&self.0.jobs);
        jobs.is_alone = true;
        for entry in jobs.entries.values_mut().filter(|entry| entry.is_asking) {
            entry.cancel();
        }
    }

    /// Returns when all have ended.
    pub fn wait(&self) {
        let jobs = lock(&self.0.jobs);
        let is_busy = |jobs: &mut Jobs| !jobs.entries.is_empty();
        drop(self.0.has_ended.wait_while(jobs, is_busy).unwrap_or_else(PoisonError::into_inner));
    }

    /// How many there are.
    #[must_use]
    pub fn count(&self) -> usize {
        lock(&self.0.jobs).entries.len()
    }
}

impl Entry {
    fn cancel(&mut self) {
        self.is_cancelled = true;
        if let Some(job) = &self.job {
            job.cancel();
        }
    }
}
