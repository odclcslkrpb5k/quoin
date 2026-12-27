//! A real OpenSSH: its server on 127.0.0.1 as this user, with keys and settings of its own. The tests'
//! user has no name in the container, and both ssh and sshd look it up: `nss_wrapper` gives it one.
//!
//! What a stand-in can't show: that the real ssh takes every option that is forced on it, that the server is
//! sent through a real login shell, and what it says to a wrong key.

use std::ffi::OsString;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};

use base::{Scan, lock};
use client::{Connection, Ended, Machines, News, State, Times};

use crate::common::{Machine, PATIENCE, host, wait_until};

/// Its machine has the files for ssh in "ssh/", and its user's home in "home/".
struct Sshd {
    machine: Machine,
    server: Child,
}

impl Drop for Sshd {
    fn drop(&mut self) {
        drop(self.server.kill());
        drop(self.server.wait());
    }
}

impl Sshd {
    fn new() -> Self {
        let machine = Machine::new();
        let home = machine.folder("home").display().to_string();
        let files = machine.folder("ssh").display().to_string();
        let (user, group) =
            (rustix::process::getuid().as_raw(), rustix::process::getgid().as_raw());
        machine.put("ssh/passwd", format!("tester:x:{user}:{group}:tester:{home}:/bin/sh\n"));
        machine.put("ssh/group", format!("tester:x:{group}:\n"));
        for key in ["host", "client", "other"] {
            let mut keygen = Command::new("ssh-keygen");
            keygen.args(["-q", "-t", "ed25519", "-N", "", "-f"]).arg(machine.at("ssh").join(key));
            assert!(keygen.status().expect("ssh-keygen runs").success());
        }
        // Nothing listens there once this is dropped. Another program could take it: a small risk.
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
        let port = port.local_addr().expect("its number").port();
        let known =
            |key: &str| format!("[127.0.0.1]:{port} {}", machine.text(&format!("ssh/{key}.pub")));
        machine.put("ssh/known", known("host"));
        machine.put("ssh/wrongly-known", known("other"));
        machine.put(
            "ssh/sshd_config",
            format!(
                "ListenAddress 127.0.0.1:{port}\nHostKey {files}/host\n\
                 AuthorizedKeysFile {files}/client.pub\nPidFile none\nUsePAM no\nStrictModes no\n\
                 PasswordAuthentication no\nKbdInteractiveAuthentication no\n"
            ),
        );
        // "ws" is as it should be, "stranger" has another key than is known, "refused" doesn't know ours.
        let host = |name: &str, key: &str, known: &str| {
            format!(
                "Host {name}\n  HostName 127.0.0.1\n  Port {port}\n  User tester\n  IdentitiesOnly yes\n  \
                 GlobalKnownHostsFile /dev/null\n  IdentityFile {files}/{key}\n  \
                 UserKnownHostsFile {files}/{known}\n"
            )
        };
        let hosts = [
            host("ws", "client", "known"),
            host("stranger", "client", "wrongly-known"),
            host("refused", "other", "known"),
        ];
        machine.put("ssh/config", hosts.concat());

        let words = Self::with_names(&machine);
        let (env, words) = words.split_first().expect("env");
        let mut sshd = Command::new(env);
        sshd.args(words).args(["/usr/sbin/sshd", "-D", "-e", "-f"]);
        sshd.arg(machine.at("ssh/sshd_config")).stdin(Stdio::null()).stderr(Stdio::null());
        let server = sshd.spawn().expect("sshd starts");
        wait_until("sshd", || TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok());
        Self { machine, server }
    }

    /// Starts a program that finds the user's name.
    fn with_names(machine: &Machine) -> Vec<OsString> {
        let set = |name: &str, path: PathBuf| {
            let mut word = OsString::from(name);
            word.push("=");
            word.push(path);
            word
        };
        vec![
            "env".into(),
            "LD_PRELOAD=libnss_wrapper.so".into(),
            set("NSS_WRAPPER_PASSWD", machine.at("ssh/passwd")),
            set("NSS_WRAPPER_GROUP", machine.at("ssh/group")),
        ]
    }

    fn machines(&self) -> Machines {
        let mut ssh = self.machine.ssh();
        ssh.command = Self::with_names(&self.machine);
        ssh.command.extend(["ssh".into(), "-F".into(), self.machine.at("ssh/config").into()]);
        Machines::new(ssh, Times::default(), |_, _| ())
    }

    fn connect(machines: &Machines, name: &str) -> Arc<Connection> {
        let connection = machines.connect(&host(name)).expect("a connection");
        wait_until("an answer", || connection.state() != State::Connecting);
        connection
    }

    fn refusal(&self, name: &str) -> Ended {
        let connection = Self::connect(&self.machines(), name);
        let State::Ended(ended) = connection.state() else { panic!("{name} let us in") };
        ended
    }
}

#[test]
fn the_real_ssh_brings_the_server_over_and_lists_a_folder() {
    let sshd = Sshd::new();
    sshd.machine.put("home/on the other side", "");
    let machines = sshd.machines();
    let connection = Sshd::connect(&machines, "ws");
    let State::Ready(met) = connection.state() else { panic!("{:?}", connection.state()) };
    let home = sshd.machine.at("home");
    assert_eq!(met.hello.home, home, "sshd's HOME, from its list of users");

    let (tell, news) = channel();
    let tell = Mutex::new(tell);
    let watching = connection.watch(&home, move |news| drop(lock(&tell).send(news)));
    let is_listed = |news: &News| {
        matches!(news, News::Scan(Scan::Chunk { entries, .. })
            if entries.iter().any(|entry| entry.name == "on the other side"))
    };
    while !is_listed(&news.recv_timeout(PATIENCE).expect("the listing")) {}
    drop(watching);
}

#[test]
fn the_real_ssh_says_why_it_refuses() {
    let sshd = Sshd::new();
    // Another machine may have taken the name: only a person can tell.
    let stranger = sshd.refusal("stranger");
    assert!(stranger.needs_login && stranger.error.text.contains("ost key"), "{stranger:?}");
    let refused = sshd.refusal("refused");
    assert!(refused.needs_login && refused.error.text.contains("Permission denied"), "{refused:?}");
}
