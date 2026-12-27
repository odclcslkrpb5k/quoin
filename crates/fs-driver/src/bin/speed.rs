//! How fast a large folder is listed, sorted, laid out and followed, against limits that the gate holds.
//! The way of a window without the window: the watcher's thread, rows, order and places. Never installed.
//!
//! `speed FOLDER` makes its files in a new folder in there, and removes them again. What costs work is
//! counted in processor time, and the best of some tries, as other programs may run beside it.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, Write as _, stderr, stdout};
use std::path::Path;
use std::process::ExitCode;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use logic::{SortBy, TypeTableBuilder};
use rustix::time::{ClockId, clock_gettime};
use view::{FileView, Folder, Mode, Place, Sizes, State, Style, Update};
use watch::{FolderWatch, watch_folder};

/// As many as the C version was measured with: more than anybody has in one folder.
const FILES: u32 = 100_000;
/// One in so many is a folder.
const FOLDERS: u32 = 50;
/// One in so many is hidden.
const HIDDEN: u32 = 40;
/// Names end in these by turns.
const ENDINGS: [&str; 8] = [".txt", ".jpg", ".tar.gz", ".c", ".PDF", "", ".mp4", ".py"];
/// How often each thing is measured. The best counts: whatever else runs only makes it slower.
const TRIES: u32 = 5;
/// The window's room for files, in pixels: a large screen.
const SIZES: Sizes = Sizes { width: 1900, height: 1000, text_height: 16 };
/// How far one step scrolls, in pixels: about a column.
const STEP: i64 = 200;
/// Steps of scrolling that are measured together, as one is too short.
const STEPS: u32 = 1000;
/// Before it counts as hanging.
const PATIENCE: Duration = Duration::from_secs(60);

/// What was measured, and the most that it may be: about three times what it took when this was written
/// (docs/claude-notes.md has the numbers), and for memory, which hardly varies, half as much again. So a busy
/// computer passes, and work that is done several times over, or grows with the square of the files, doesn't.
struct Measured {
    what: &'static str,
    unit: &'static str,
    got: f64,
    limit: f64,
}

fn failed(what: &str) -> io::Error {
    io::Error::other(what.to_owned())
}

/// The processor time of all threads of this program until now.
fn worked() -> Duration {
    Duration::try_from(clock_gettime(ClockId::ProcessCPUTime)).unwrap_or_default()
}

fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

/// The least processor time that `work` takes, in milliseconds.
fn best(mut work: impl FnMut()) -> f64 {
    let one = |_| {
        let before = worked();
        work();
        ms(worked().saturating_sub(before))
    };
    (0..TRIES).map(one).fold(f64::INFINITY, f64::min)
}

/// The memory that this program has now, in bytes.
fn memory() -> io::Result<f64> {
    let text = fs::read_to_string("/proc/self/status")?;
    let line = text.lines().find_map(|line| line.strip_prefix("VmRSS:"));
    let kib = line.and_then(|line| line.trim().strip_suffix(" kB")?.parse::<u32>().ok());
    kib.map(|kib| f64::from(kib) * 1024.0).ok_or_else(|| failed("no VmRSS"))
}

fn fill(folder: &Path) -> io::Result<()> {
    for (n, ending) in (0..FILES).zip(ENDINGS.iter().cycle()) {
        let dot = if n % HIDDEN == 1 { "." } else { "" };
        if n % FOLDERS == 0 {
            fs::create_dir(folder.join(format!("{dot}Folder {n}")))?;
        } else {
            // Not in order, as a folder's names never come.
            let number = u64::from(n).wrapping_mul(7919) % 100_003;
            let stem = if n % 3 == 0 { "Report" } else { "photo" };
            File::create(folder.join(format!("{dot}{stem}_{number}{ending}")))?;
        }
    }
    Ok(())
}

/// A folder as a window shows it.
struct Shown {
    view: FileView,
    updates: Receiver<Update>,
    _watch: FolderWatch,
    start: Instant,
}

impl Shown {
    fn of(folder: &Path) -> io::Result<Self> {
        let mut types = TypeTableBuilder::new();
        for ending in ENDINGS.iter().filter(|ending| !ending.is_empty()) {
            types.add(ending.trim_start_matches('.').as_bytes(), "text/plain", 50, false);
        }
        let types = types.finish();
        let (tell, updates) = channel();
        let watch = watch_folder(folder, move |scan| drop(tell.send(Update::new(scan, &types))))?;
        let view = FileView::new(Folder::new(SortBy::Name, false), Mode::Compact);
        Ok(Self { view, updates, _watch: watch, start: Instant::now() })
    }

    fn until(&mut self, is_there: impl Fn(&Folder) -> bool) -> io::Result<()> {
        while !is_there(self.view.folder()) {
            let update = self.updates.recv_timeout(PATIENCE).map_err(|_late| failed("it hangs"))?;
            self.view.update([update], self.start.elapsed());
        }
        Ok(())
    }

    fn ready(folder: &Path) -> io::Result<Self> {
        let mut shown = Self::of(folder)?;
        shown.until(|folder| folder.state() == &State::Ready)?;
        Ok(shown)
    }

    /// `fonts`: a new number has every name measured again.
    fn lay_out(&mut self, fonts: u64) {
        self.view.layout(SIZES, fonts, width);
    }
}

/// As a font would have it: the toolkit's own measuring is the toolkit's to watch.
fn width(style: Style, name: &str) -> i32 {
    let letter = if style == Style::Plain { 7 } else { 8 };
    i32::try_from(name.len()).unwrap_or(i32::MAX).saturating_mul(letter)
}

/// From a new file to its row, in milliseconds.
fn latency(shown: &mut Shown, folder: &Path) -> io::Result<f64> {
    let mut least = f64::INFINITY;
    for n in 0..TRIES {
        let name = OsString::from(format!("new file {n}"));
        let start = Instant::now();
        File::create(folder.join(&name))?;
        shown.until(|folder| folder.find(OsStr::new(&name)).is_some())?;
        least = least.min(ms(start.elapsed()));
    }
    Ok(least)
}

/// One step of scrolling and all that it brings into sight, in microseconds.
fn scrolling(view: &mut FileView) -> io::Result<f64> {
    let all = Place { x: 0, y: 0, width: SIZES.width, height: SIZES.height };
    let mut seen = 0;
    let time = best(|| {
        view.scroll_to(0);
        for _ in 0..STEPS {
            view.scroll_by(STEP);
            seen = view.items(all).count();
        }
    });
    if seen == 0 {
        return Err(failed("nothing in sight"));
    }
    Ok(time * 1000.0 / f64::from(STEPS))
}

fn measure(folder: &Path) -> io::Result<Vec<Measured>> {
    let mut all = Vec::new();
    let mut add = |what, unit, got, limit| all.push(Measured { what, unit, got, limit });
    // First, as what was freed before would be taken again.
    let before = memory()?;
    let mut shown = Shown::ready(folder)?;
    let per_file = (memory()? - before) / f64::from(FILES);
    if u32::try_from(shown.view.folder().len_with_hidden()) != Ok(FILES) {
        return Err(failed("files are missing"));
    }
    let mut listing = Ok(());
    let time = best(|| {
        if listing.is_ok() {
            listing = Shown::ready(folder).map(drop);
        }
    });
    listing?;
    add("listing", "ms", time, 1300.0);
    add("memory for each file", "bytes", per_file, 260.0);
    let view = &mut shown.view;
    let time = best(|| {
        view.set_sort_by(SortBy::Modified);
        view.set_sort_by(SortBy::Name);
    });
    add("sorting by time and by name", "ms", time, 200.0);
    let time = best(|| {
        view.set_shows_hidden(true);
        view.set_shows_hidden(false);
    });
    add("showing and hiding hidden files", "ms", time, 120.0);
    let mut fonts = 0_u64;
    let time = best(|| {
        fonts = fonts.wrapping_add(1);
        shown.lay_out(fonts);
    });
    add("first layout", "ms", time, 60.0);
    add("a step of scrolling", "µs", scrolling(&mut shown.view)?, 100.0);
    add("a new file is seen after", "ms", latency(&mut shown, folder)?, 50.0);
    Ok(all)
}

fn run(parent: &Path) -> io::Result<bool> {
    let folder = parent.join(format!("quoin-speed-{}", std::process::id()));
    fs::create_dir(&folder)?;
    let measured = fill(&folder).and_then(|()| measure(&folder));
    fs::remove_dir_all(&folder)?;
    let mut is_good = true;
    let mut out = stdout().lock();
    for Measured { what, unit, got, limit } in measured? {
        // Also for what is no number.
        let is_within = got <= limit;
        is_good &= is_within;
        let says = if is_within { "ok      " } else { "TOO MUCH" };
        writeln!(out, "{says} {what:32} {got:8.1} {unit:5} of {limit:6.0}")?;
    }
    Ok(is_good)
}

fn main() -> ExitCode {
    let Some(parent) = std::env::args_os().nth(1) else {
        drop(writeln!(stderr(), "usage: speed FOLDER"));
        return ExitCode::from(2);
    };
    match run(Path::new(&parent)) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(why) => {
            drop(writeln!(stderr(), "speed: {why}"));
            ExitCode::from(2)
        }
    }
}
