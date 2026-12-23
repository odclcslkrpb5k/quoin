//! `AppImage`s' own names and icons, found in the background. A program of its own reads them
//! (quoin-appimage), which can do nothing but that, and its answers are kept: a file is read again
//! only once it has changed, or when another Quoin comes, which may read more of it. Until an answer
//! comes, and whenever there is none, the file's own name and the usual icon are right.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use base::{Error, Kind, lock, to_name, with_unseen};
use logic::{APP_ANSWER_MAX, APP_ICON_MAX, AppAbout, Pixels};
use programs::{Limits, capture};
use watch::Stop;

use crate::folders::Folders;
use crate::read;

/// What the helper may take: an image of gigabytes on a slow disk is a few seconds.
const LIMITS: Limits = Limits { time: Duration::from_secs(15), bytes: APP_ANSWER_MAX };
/// What a kept answer starts with.
const MAGIC: &[u8] = b"QUOIN-LABEL 1\n";

/// An `AppImage` as it was when it was listed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppFile {
    pub path: PathBuf,
    pub mtime_ns: i64,
    pub size: u64,
}

/// What to show for one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub file: AppFile,
    /// Such as "Krita 5.2". None: the file's name.
    pub text: Option<String>,
    /// A square of the size that was asked for. None: the usual icon.
    pub icon: Option<Pixels>,
}

struct Want {
    file: AppFile,
    side: u32,
}

struct Finder {
    /// The program that reads them.
    helper: PathBuf,
    /// Which Quoin this is.
    build: String,
    /// Where answers are kept.
    folder: PathBuf,
    stop: Stop,
    tell: Box<dyn Fn(Label) + Send + Sync>,
}

/// The helper's exit status for a file that isn't an `AppImage`.
const NOTHING: i32 = 1;

/// Finds labels until it is dropped. Costs nothing before the first is wanted.
pub struct Labels {
    finder: Arc<Finder>,
    wants: Mutex<Option<Sender<Want>>>,
}

impl std::fmt::Debug for Labels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Labels").field("helper", &self.finder.helper).finish_non_exhaustive()
    }
}

/// A name for the file with the answer for `path`: FNV-1a. Two paths with the same one only take
/// turns, as the answer says whose it is.
fn number_of(path: &OsStr) -> u64 {
    path.as_bytes().iter().fold(0xCBF2_9CE4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3)
    })
}

impl Finder {
    /// What a kept answer has to start with to be for this file as it is, and for this Quoin.
    fn head(&self, file: &AppFile) -> Vec<u8> {
        let mut head = MAGIC.to_vec();
        head.extend(file.mtime_ns.to_le_bytes());
        head.extend(file.size.to_le_bytes());
        for text in [self.build.as_bytes(), file.path.as_os_str().as_bytes()] {
            head.extend(text.len().to_le_bytes());
            head.extend(text);
        }
        head
    }

    /// The helper's answer. Empty if the file has none, which is worth knowing as well; an error if
    /// that is unknown: the helper didn't get to say so, or can't open the file now.
    fn ask(&self, path: &Path) -> Result<Vec<u8>, Error> {
        drop(std::fs::File::open(path).map_err(|why| Error::new(Kind::Failed, why.to_string()))?);
        let mut command = Command::new(&self.helper);
        command.arg(path).arg(APP_ICON_MAX.to_string());
        let output = capture(&mut command, LIMITS, Some(&self.stop))?;
        match output.status.code() {
            Some(0) if AppAbout::parse(&output.out).is_some() => Ok(output.out),
            Some(0 | NOTHING) => Ok(Vec::new()),
            Some(_) | None => Err(Error::new(Kind::Failed, "The helper didn't answer")),
        }
    }

    fn keep(&self, path: &Path, bytes: &[u8]) -> Result<(), Error> {
        use std::os::unix::fs::DirBuilderExt as _;
        let mut builder = std::fs::DirBuilder::new();
        let made = builder.recursive(true).mode(0o700).create(&self.folder);
        made.map_err(|why| Error::new(Kind::Failed, why.to_string()))?;
        fs::write_whole(path, bytes)
    }

    fn about(&self, file: &AppFile) -> AppAbout {
        let kept_at = self.folder.join(format!("{:016x}", number_of(file.path.as_os_str())));
        let head = self.head(file);
        let kept = read(&kept_at).ok().flatten();
        let kept = kept.as_deref().and_then(|kept| kept.strip_prefix(head.as_slice()));
        if let Some(kept) = kept {
            if kept.is_empty() {
                return AppAbout::default();
            }
            if let Some(about) = AppAbout::parse(kept) {
                return about;
            }
        }
        // It may be known the next time.
        let Ok(answer) = self.ask(&file.path) else { return AppAbout::default() };
        // Without a place for it, it is asked again.
        drop(self.keep(&kept_at, &[head.as_slice(), &answer].concat()));
        AppAbout::parse(&answer).unwrap_or_default()
    }

    fn run(&self, wants: &Receiver<Want>) {
        while let Ok(Want { file, side }) = wants.recv() {
            if self.stop.is_set() {
                return;
            }
            let about = self.about(&file);
            if self.stop.is_set() {
                return;
            }
            let name = file.path.file_name().map(|name| to_name(name.as_bytes()));
            let text = about.label(&name.unwrap_or_default());
            let text = text.map(|text| with_unseen(&text).into_owned());
            let icon = about.icon.map(|icon| icon.in_square(side));
            (self.tell)(Label { file, text, icon });
        }
    }
}

impl Labels {
    /// `helper` reads `AppImage`s; `build` is this Quoin's; `tell` gets the answers, in the order in
    /// which they were wanted, on another thread.
    ///
    /// # Errors
    /// When there are too many open files.
    pub fn new(
        folders: &Folders,
        helper: &Path,
        build: &str,
        tell: impl Fn(Label) + Send + Sync + 'static,
    ) -> Result<Self, Error> {
        let stop =
            Stop::new().map_err(|why| Error::from_errno(why.raw_os_error().unwrap_or_default()))?;
        let finder = Finder {
            helper: helper.to_owned(),
            build: build.to_owned(),
            folder: folders.cache.join("quoin/labels"),
            stop,
            tell: Box::new(tell),
        };
        Ok(Self { finder: Arc::new(finder), wants: Mutex::default() })
    }

    /// Finds the label of a file, with an icon for a square of `side` pixels. Without a thread to do
    /// it on there is no answer.
    pub fn want(&self, file: AppFile, side: u32) {
        let mut wants = lock(&self.wants);
        let wants = wants.get_or_insert_with(|| {
            let (sender, inbox) = channel();
            let finder = Arc::clone(&self.finder);
            let thread = thread::Builder::new().name("labels".to_owned());
            drop(thread.spawn(move || finder.run(&inbox)));
            sender
        });
        drop(wants.send(Want { file, side: side.min(APP_ICON_MAX) }));
    }
}

impl Drop for Labels {
    fn drop(&mut self) {
        self.finder.stop.set();
    }
}
