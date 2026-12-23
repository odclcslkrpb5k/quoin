//! How ssh is run.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use logic::{Host, split_words};

/// What holds whatever `~/.ssh/config` says: no terminal, no escape character and no questions; no
/// shared connection, which may be dead; nothing forwarded through a session that lasts for hours; no
/// command in place of ours; and no machine that nobody has vouched for yet.
const FORCED: [&str; 28] = [
    "-T",
    "-e",
    "none",
    "-o",
    "BatchMode=yes",
    "-o",
    "ControlMaster=no",
    "-o",
    "ControlPath=none",
    "-o",
    "ClearAllForwardings=yes",
    "-o",
    "ForwardAgent=no",
    "-o",
    "ForwardX11=no",
    "-o",
    "RemoteCommand=none",
    "-o",
    "RequestTTY=no",
    "-o",
    "ConnectTimeout=10",
    "-o",
    "StrictHostKeyChecking=yes",
    "-o",
    "ServerAliveInterval=10",
    "-o",
    "ServerAliveCountMax=3",
    "--",
];

/// The ssh to use, and the quoin-serve to have over there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ssh {
    /// The program, and arguments that come before all others.
    pub command: Vec<OsString>,
    /// The quoin-serve that is sent. None if there is none.
    pub serve: Option<PathBuf>,
    /// The build that it is, and that is spoken to there: a git hash.
    pub build: String,
}

impl Ssh {
    /// `QUOIN_SSH` replaces ssh, and `QUOIN_SERVE` the quoin-serve next to this program.
    #[must_use]
    pub fn from_env(build: &str) -> Self {
        let words = std::env::var("QUOIN_SSH").ok().and_then(|text| split_words(&text).ok());
        let words = words.filter(|words| !words.is_empty());
        let command = words.unwrap_or_else(|| vec!["ssh".to_owned()]);
        let beside_us = || {
            let us = std::env::current_exe().ok()?;
            Some(us.with_file_name("quoin-serve"))
        };
        let serve = std::env::var_os("QUOIN_SERVE").map(PathBuf::from).or_else(beside_us);
        let command = command.into_iter().map(OsString::from).collect();
        Self { command, serve, build: build.to_owned() }
    }

    /// The folder there that this build goes to, from the home folder, where sshd starts commands.
    pub(crate) fn folder_there(&self) -> String {
        format!(".cache/quoin/serve/{}", self.build)
    }

    /// What starts it. A shell of our own choice says whether it is there: the user's may be any.
    pub(crate) fn start_there(&self) -> String {
        format!("exec sh -c 'exec {}'", self.serve_there())
    }

    fn serve_there(&self) -> String {
        format!("{}/quoin-serve", self.folder_there())
    }

    fn with(&self, arguments: &[&str]) -> Vec<OsString> {
        let mut command = self.command.clone();
        command.extend(arguments.iter().map(OsString::from));
        command
    }

    /// Runs `command` there, with nobody at the keyboard. No path or name may be in it: a shell
    /// reads it.
    pub(crate) fn quietly(&self, host: &Host, command: &str) -> Vec<OsString> {
        let mut all = self.with(&FORCED);
        all.extend([host.as_str(), command].map(OsString::from));
        all
    }

    /// For a terminal: a login shell in `folder` there. The user's own configuration applies, and ssh
    /// may ask. The path goes as hexadecimal digits, so that no shell reads it as anything else.
    #[must_use]
    pub fn shell(&self, host: &Host, folder: &Path) -> Vec<OsString> {
        let hex = base::to_hex(folder.as_os_str());
        self.with(&["-t", "--", host.as_str(), &self.serve_there(), "--shell-at", &hex])
    }

    /// For a terminal: logs in and does nothing, so that a person can unlock a key, which the agent
    /// then keeps, or say that they know the machine.
    #[must_use]
    pub fn log_in(&self, host: &Host) -> Vec<OsString> {
        self.with(&["-o", "AddKeysToAgent=yes", "--", host.as_str(), "true"])
    }
}
