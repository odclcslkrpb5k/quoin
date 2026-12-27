#!/usr/bin/env python3
"""quoin-serve judged from outside: this is the window's end of the wire, written from the
protocol's description. Three judges:

- What each test here expects of $QUOIN_SERVE, whatever language that is written in.
- $SERVE_REFEREE, if set: the other version, asked the same questions about the same files, and given
  the same answers of git, most of them invented (SECONDS_EACH seconds of them).

- tests/golden/git.txt: words of git's, and what the C version made of them. It outlives the C.

ONLY_RUST=1 adds what the C version never promised. Prints TAP.
`serve.py --write` writes the golden file (from $SERVE_REFEREE)."""

import json
import os
import random
import re
import resource
import select
import shutil
import signal
import socket
import stat
import struct
import subprocess
import sys
import tempfile
import time

from proto import KINDS

SERVE = os.environ["QUOIN_SERVE"]
REFEREE = os.environ.get("SERVE_REFEREE")
ONLY_RUST = os.environ.get("ONLY_RUST") == "1"
NAME_OF = {number: kind for kind, number in KINDS.items()}
SECONDS = 30
SERVER_BIT = 1 << 63
WINDOW = 1 << 20
SESSION = tempfile.mkdtemp(prefix="quoin-serve-")
root = SESSION
servers = []


class Wrong(Exception):
    pass


def check(ok, *what):
    if not ok:
        raise Wrong(" ".join(str(w) for w in what))


def same(what, got, want):
    check(got == want, f"{what}: {got!r}, not {want!r}")


# ---- files ----

def at(rel):
    return os.path.join(root, rel)


def make(rel, content=b""):
    """A file with `content`, or a folder when `rel` ends in a slash."""
    if rel.endswith("/"):
        os.makedirs(at(rel), exist_ok=True)
        return at(rel[:-1])
    os.makedirs(os.path.dirname(at(rel)), exist_ok=True)
    with open(at(rel), "wb") as f:
        f.write(content)
    return at(rel)


def content(path):
    with open(path, "rb") as f:
        return f.read()


# ---- the format ----

def string(s):
    s = os.fsencode(s)
    return struct.pack("<H", len(s)) + s


def details(path, name=""):
    """What LSTAT answers."""
    st = os.lstat(path)
    link = os.readlink(path) if stat.S_ISLNK(st.st_mode) else ""
    return string(name) + struct.pack(
        "<IIIQQQQQqqq", st.st_mode, st.st_uid, st.st_gid, st.st_nlink, st.st_size, st.st_dev, st.st_ino,
        st.st_rdev, st.st_atime_ns, st.st_mtime_ns, st.st_ctime_ns) + string(link)


def token(path):
    st = os.stat(path)
    return struct.pack("<QQQQqq", st.st_dev, st.st_ino, st.st_size, st.st_nlink, st.st_mtime_ns, st.st_ctime_ns)


JOBS = {"copy": 0, "move": 1, "trash": 2, "delete": 3, "upload": 4, "rename": 5, "file": 6, "folder": 7,
        "executable": 8, "plain": 9, "permissions": 10, "run": 11}


def job(kind, target="", session=None, name="", command=(), opened=bytes(48), rwx=0):
    return (bytes([JOBS[kind], session is not None]) + struct.pack("<Q", session or 0) + string(target) + opened
            + string(name) + struct.pack("<IH", rwx, len(command)) + b"".join(string(w) for w in command))


def sources(*paths):
    return struct.pack("<I", len(paths)) + b"".join(string(p) for p in paths)


class Reader:
    def __init__(self, data):
        self.data, self.at = data, 0

    def take(self, form):
        value = struct.unpack_from("<" + form, self.data, self.at)
        self.at += struct.calcsize("<" + form)
        return value if len(value) > 1 else value[0]

    def bytes(self, count):
        self.at += count
        return self.data[self.at - count:self.at]

    def string(self):
        return self.bytes(self.take("H"))

    def details(self):
        name = self.string()
        return name, self.take("IIIQQQQQqqq"), self.string()


def failure(payload):
    r = Reader(payload)
    return r.take("I"), r.string().decode()


# ---- the program ----

class Server:
    """A running quoin-serve, spoken to one message at a time. `files`: answers its own questions, as
    the window does for a copy from there; a test puts its own answers in `lies`, by kind."""

    def __init__(self, program=None, env=None):
        self.process = subprocess.Popen([program or SERVE], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=subprocess.PIPE, env={**os.environ, **(env or {})}, bufsize=0,
                                        cwd="/")
        servers.append(self)
        self.input, self.waiting, self.lies, self.asked = b"", [], {}, []
        self.reads, self.next = {}, 100
        line = self.until(lambda: b"\n" in self.input, "greeting")
        check(line, "no greeting")
        self.greeting, self.input = self.input.split(b"\n", 1)

    def until(self, ready, what):
        """Reads until `ready`; False when the other side has closed before."""
        end = time.monotonic() + SECONDS
        while not ready():
            left = end - time.monotonic()
            check(left > 0, "waited in vain for", what)
            if not select.select([self.process.stdout], [], [], left)[0]:
                continue
            data = os.read(self.process.stdout.fileno(), 1 << 20)
            if not data:
                return False
            self.input += data
        return True

    def channel(self):
        self.next += 1
        return self.next

    def raw(self, data):
        view = memoryview(data)
        while view:
            view = view[os.write(self.process.stdin.fileno(), view):]

    def send(self, channel, kind, payload=b""):
        self.raw(struct.pack("<IBQ", len(payload) + 9, KINDS[kind], channel) + payload)

    def has_frame(self):
        return len(self.input) >= 4 and len(self.input) >= 4 + struct.unpack_from("<I", self.input)[0]

    def receive(self):
        """The next message: (channel, kind, payload); None when it has ended."""
        if not self.until(self.has_frame, "a message"):
            return None
        size, kind, channel = struct.unpack_from("<IBQ", self.input)
        payload, self.input = self.input[13:4 + size], self.input[4 + size:]
        return channel, NAME_OF[kind], payload

    def answer(self, channel, *kinds):
        """The next message of these kinds on `channel`. Others are kept, in order."""
        for i, (got, kind, payload) in enumerate(self.waiting):
            if got == channel and (not kinds or kind in kinds):
                del self.waiting[i]
                return kind, payload
        end = time.monotonic() + SECONDS
        while True:
            check(time.monotonic() < end, "waited in vain for", kinds)
            message = self.receive()
            if message is None:
                raise Wrong(f"it ended: {self.said()}")
            got, kind, payload = message
            if got & SERVER_BIT and kind in ("list", "lstat", "read", "credit", "cancel", "remove"):
                self.serve(got, kind, payload)
            elif got == channel and (not kinds or kind in kinds):
                return kind, payload
            else:
                self.waiting.append(message)

    def ask(self, kind, payload=b"", *kinds):
        channel = self.channel()
        self.send(channel, kind, payload)
        return self.answer(channel, *kinds)

    def session(self, records=False):
        channel = self.channel()
        self.send(channel, "session", bytes([records]))
        return channel

    def list(self, session, path):
        """Kind and entries (or the failure)."""
        channel, entries = self.channel(), []
        self.send(channel, "list", struct.pack("<Q", session) + string(path))
        while True:
            kind, payload = self.answer(channel)
            if kind != "listing":
                return kind, failure(payload)
            r = Reader(payload)
            is_last, count = r.take("BI")
            entries += [r.details() for _ in range(count)]
            if is_last:
                return kind, entries

    def start(self, work, *paths):
        channel = self.channel()
        self.send(channel, "sources", sources(*paths))
        self.send(channel, "job", work)
        return channel

    def end_of(self, channel):
        """How a job ended: names it made, and its failure or None."""
        made = []
        while True:
            kind, payload = self.answer(channel, "created", "done", "failed", "question", "uploaded")
            check(kind != "question", "a question:", payload)
            if kind == "created":
                r = Reader(payload)
                made += [r.string() for _ in range(r.take("I"))]
            elif kind != "uploaded":
                return made, None if kind == "done" else failure(payload)

    def job(self, work, *paths):
        return self.end_of(self.start(work, *paths))

    # ---- the window's own files, for copies from there ----

    def serve(self, channel, kind, payload):
        r = Reader(payload)
        if kind == "cancel":
            self.asked.append((kind, channel))
            self.reads.pop(channel, None)
            return
        if kind == "credit":
            if channel in self.reads:
                self.reads[channel][1] += r.take("I")
                self.feed(channel)
            return
        r.take("Q")
        path = os.fsdecode(r.string())
        self.asked.append((kind, path))
        lie = self.lies.get(kind)
        if lie and lie(channel, path):
            return
        if not os.path.lexists(path):
            self.send(channel, "failed", struct.pack("<I", 1) + string("No such file or directory"))
        elif kind == "lstat":
            self.send(channel, "stated", details(path))
        elif kind == "list":
            names = sorted(os.listdir(path))
            self.send(channel, "listing", struct.pack("<BI", 1, len(names))
                      + b"".join(details(os.path.join(path, n), n) for n in names))
        elif kind == "remove":
            self.send(channel, "removed")
        else:
            self.reads[channel] = [open(path, "rb"), r.take("I"), token(path)]
            self.feed(channel)

    def feed(self, channel):
        file, credit, was = self.reads[channel]
        while credit:
            data = file.read(min(credit, 65536))
            if not data:
                file.close()
                del self.reads[channel]
                self.send(channel, "end", b"\0" + was)
                return
            self.send(channel, "data", data)
            credit -= len(data)
        self.reads[channel][1] = 0

    # ---- its end ----

    def said(self):
        return self.process.stderr.read().decode(errors="replace").strip()

    def finish(self):
        """Closes its input; gives its exit status."""
        self.process.stdin.close()
        return self.ended()

    def ended(self):
        while self.receive() is not None:
            pass
        return self.process.wait(SECONDS)


def refused(*messages):
    """The status of a server that got these."""
    server = Server()
    for channel, kind, payload in messages:
        try:
            server.send(channel, kind, payload)
        except BrokenPipeError:
            break
    return server.ended()


# ---- tests ----

def test_greeting():
    server = Server()
    version = subprocess.run([SERVE, "--version"], capture_output=True, text=True, check=True).stdout
    build = version.split()[1]
    says = [f"quoin-serve {build} (protocol 4{language})\n" for language in (", Rust", "")]
    check(version in says[:1 if ONLY_RUST else 2], "version:", version)
    same("greeting", server.greeting, f"QUOIN-SERVE 4 {build}".encode())
    kind, payload = server.answer(0)
    same("first", kind, "hello")
    r = Reader(payload)
    same("protocol", r.take("I"), 4)
    same("build", r.string().decode(), build)
    r.string()
    same("user", r.take("I"), os.getuid())
    same("home", r.string(), os.fsencode(os.environ["HOME"]))
    same("status at the end", server.finish(), 0)
    for arguments in (["--nonsense"], ["--version", "x"], ["--shell-at"], ["--shell-at", "2f", "x"],
                      ["--shell-at", ""], ["--shell-at", "2"], ["--shell-at", "2F"], ["--shell-at", "00"]):
        p = subprocess.run([SERVE, *arguments], capture_output=True, check=False)
        same(f"status with {arguments}", (p.returncode, p.stdout), (2, b""))


def test_shell():
    folder = make("odd 'name\n$(x)/")
    script = make("bin/shell", b"#!/bin/sh\npwd\necho \"$0\"\n")
    os.chmod(script, 0o755)

    def run(path, shell):
        return subprocess.run([SERVE, "--shell-at", os.fsencode(path).hex()], capture_output=True, check=False,
                              cwd="/", env={**os.environ, "SHELL": shell})
    p = run(folder, script)
    same("where", p.stdout.rsplit(b"\n", 2)[0], os.fsencode(folder))
    p = run(at("missing"), script)
    same("folder that is gone", (p.returncode, p.stdout.split(b"\n")[0]), (0, b"/"))
    check(p.stderr, "it says nothing about it")
    p = run(folder, at("bin/missing"))
    same("shell that is gone", p.returncode, 127)


def test_misunderstood():
    folder, watch = make("w/"), string(SESSION)
    one = struct.pack("<Q", 1)
    for what, messages in {
        "watch on channel 0": [(0, "watch", watch)],
        "watch twice": [(5, "watch", watch), (5, "watch", watch)],
        "read on channel 0": [(1, "session", b"\0"), (0, "read", one + string(folder) + bytes(4))],
        "read twice": [(1, "session", b"\0")] + [(2, "read", one + string(make("f", b"x")) + bytes(4))] * 2,
        "session twice": [(1, "session", b"\0")] * 2,
        "job without sources": [(3, "job", job("trash"))],
        "sources on channel 0": [(0, "sources", sources("/x"))],
        "what only a server says": [(3, "done", b"")],
        "hello": [(0, "hello", struct.pack("<I", 4) + string("dev") + string("") + bytes(4) + string("/"))],
        "relative path": [(3, "get_info", string("x"))],
        "path with ..": [(3, "job", b"")],
    }.items():
        same(what, refused(*messages), 3)
    same("too many sessions", refused(*((n, "session", b"\0") for n in range(1, 1026))), 3)
    server = Server()
    server.raw(b"\xff\xff\xff\xff")
    same("frame of 4 GiB", server.ended(), 3)
    # Late answers to what has ended are nobody's fault.
    server = Server()
    for kind, payload in (("removed", b""), ("data", b"x"), ("failed", struct.pack("<I", 0) + string("x")),
                          ("end", b"\0" + bytes(48)), ("credit", bytes(4)), ("cancel", b""), ("unwatch", b""),
                          ("forget", b""), ("answer", b"\0\0")):
        server.send(SERVER_BIT | 77, kind, payload)
    same("late answers", server.ask("ping")[0], "pong")


def test_busy():
    server, session = Server(), None
    session = server.session()
    file = make("big", b"z" * 200000)
    reads = [server.channel() for _ in range(17)]
    for channel in reads:       # allowed nothing, so they stay
        server.send(channel, "read", struct.pack("<Q", session) + string(file) + bytes(4))
    kind, payload = server.answer(reads[-1])
    same("seventeenth", (kind, failure(payload)[1]), ("failed", "Too many requests at once"))
    server.send(reads[0], "cancel")
    end = time.monotonic() + SECONDS
    while server.ask("get_info", string(file))[0] == "failed":      # it takes a moment to end
        check(time.monotonic() < end, "no place became free")
    server.send(reads[1], "credit", struct.pack("<I", 100))
    same("as much as allowed", server.answer(reads[1]), ("data", b"z" * 100))
    jobs = [server.start(job("run", target=root, command=("sleep", "60")), root) for _ in range(9)]
    same("ninth job", server.end_of(jobs[-1])[1][1], "Too many jobs at once")
    for channel in jobs[:-1]:
        server.send(channel, "cancel")
    for channel in jobs[:-1]:
        check(server.end_of(channel)[1], "a cancelled job was done")
    for channel in reads[1:-1]:
        server.send(channel, "cancel")
    same("status", server.finish(), 0)


def test_sessions():
    server = Server()
    folder = make("s/")
    make("s/kept", b"1"), make("s/gone", b"2")
    kind, why = server.list(999, folder)
    same("no session", (kind, why[1]), ("failed", "Not a session of this machine"))
    plain, moving = server.session(), server.session(records=True)
    request = lambda session, path: struct.pack("<Q", session) + string(path)
    server.list(plain, folder)
    kind, payload = server.ask("remove", request(plain, folder))
    same("remove in a copy", failure(payload)[1], "Only what a move copied can be removed")
    kind, payload = server.ask("remove", request(moving, "/"))
    same("remove /", (kind, failure(payload)[1]), ("failed", "That can't be removed"))
    kind, _ = server.ask("remove", request(moving, folder))
    same("remove unseen", kind, "failed")
    server.ask("lstat", request(moving, folder))
    server.list(moving, folder)
    make("s/kept", b"changed")
    server.list(moving, folder)         # the first time counts
    kind, _ = server.ask("remove", request(moving, folder))
    same("remove changed", (kind, sorted(os.listdir(folder))), ("failed", ["kept"]))
    server.send(moving, "forget")
    kind, _ = server.ask("remove", request(moving, folder))
    same("remove when over", (kind, os.path.exists(folder)), ("failed", True))


def test_window_reads():
    server, session = Server(), None
    session = server.session()
    data = random.Random(1).randbytes(300000)
    path = make("read", data)
    channel, got = server.channel(), b""
    server.send(channel, "read", struct.pack("<Q", session) + string(path) + struct.pack("<I", 100000))
    while len(got) < 100000:
        kind, payload = server.answer(channel)
        same("kind", kind, "data")
        got += payload
    same("size within the credit", len(got), 100000)
    server.send(channel, "credit", struct.pack("<I", 2**32 - 1))
    while (answer := server.answer(channel))[0] == "data":
        got += answer[1]
    same("end", answer, ("end", b"\0" + token(path)))
    check(got == data, "other contents")
    for what, path in (("folder", root), ("missing", at("missing")), ("pipe", at("pipe"))):
        if what == "pipe":
            os.mkfifo(path)
        same(what, server.ask("read", struct.pack("<Q", session) + string(path) + bytes(4))[0], "failed")


def there():
    make("there/tree/deep/file", b"deep")
    make("there/tree/big", random.Random(2).randbytes(3 * WINDOW + 5))
    os.chmod(at("there/tree/big"), 0o640)
    os.symlink("nowhere", at("there/tree/link"))
    return at("there/tree"), make("here/")


def test_copy_from_the_window():
    server = Server()
    tree, here = there()
    session = 7
    same("copy", server.job(job("copy", here, session), tree), ([b"tree"], None))
    for name in ("deep/file", "big"):
        same(name, content(at("here/tree/" + name)) == content(at("there/tree/" + name)), True)
    same("mode", os.stat(at("here/tree/big")).st_mode & 0o777, 0o640)
    same("link", os.readlink(at("here/tree/link")), "nowhere")
    channel = server.start(job("copy", here, session), tree + "/missing")
    same("missing", server.answer(channel, "question", "done", "failed")[0], "question")
    server.send(channel, "answer", b"\1\0")
    same("made of it", server.end_of(channel)[0], [])
    server.asked.clear()
    os.rename(at("here/tree"), at("before"))
    same("move", server.job(job("move", here, session), tree), ([b"tree"], None))
    same("removed there", server.asked[-1], ("remove", tree))


def test_lying_window():
    """A window whose answers make no sense: the copy fails, and nothing is left of it."""
    tree, here = there()
    st = details(tree + "/big", "big")
    skip = b"\1\0"

    def attempt(lies, source=tree):
        server = Server()
        server.lies = {kind: (lambda lie: lambda c, p: lie(server, c, p))(lie) for kind, lie in lies.items()}
        channel, texts = server.start(job("copy", here, 7), source), []
        while True:
            kind, payload = server.answer(channel, "done", "failed", "question")
            if kind == "question":
                r = Reader(payload)
                r.take("BB"), r.string()
                texts.append(failure(payload[r.at:])[1])
                server.send(channel, "answer", skip)
            else:
                texts += [failure(payload)[1]] if kind == "failed" else []
                break
        left = [n for _, folders, files in os.walk(here) for n in files if n.startswith(".")]
        same("temporary files left", left, [])
        for name in os.listdir(here):
            shutil.rmtree(at("here/" + name)) if os.path.isdir(at("here/" + name)) else os.remove(at("here/" + name))
        same("still there", server.ask("ping")[0], "pong")
        return " | ".join(texts)

    def twice(server, channel, _):
        server.send(channel, "listing", struct.pack("<BI", 0, 1) + st)
        server.send(channel, "listing", struct.pack("<BI", 1, 1) + st)
        return True

    def changed(server, channel, _):
        server.send(channel, "data", b"half")
        server.send(channel, "end", b"\1" + bytes(48))
        return True

    def other(server, channel, _):
        server.send(channel, "removed")
        return True

    def gives_up(server, channel, _):
        server.send(channel, "data", b"half")
        server.send(channel, "failed", struct.pack("<I", 0) + string("no more"))
        return True

    big = tree + "/big"
    for what, lies, source, wanted in (
        ("a name twice", {"list": twice}, tree, "listed a name twice"),
        ("a file that changed", {"read": changed}, big, "changed while it was being copied"),
        ("a read that fails", {"read": gives_up}, big, "no more"),
        ("removed for a file", {"read": other}, big, "doesn't understand"),
        ("removed for details", {"lstat": other}, big, "doesn't understand"),
        ("removed for a list", {"list": other}, tree, "doesn't understand"),
    ):
        text = attempt(lies, source)
        check(wanted in text, f"{what}: {text!r}")

    # What answers no question ends it all.
    server = Server()
    server.lies = {"lstat": lambda channel, _: server.send(channel, "ping") or True}
    server.start(job("copy", here, 7), big)
    try:
        server.answer(0, "bye")
    except Wrong:
        pass
    same("status after a question for an answer", server.process.wait(SECONDS), 3)


def test_questions():
    server = Server()
    source = make("q/file", b"new")
    into = make("q/into/")
    replace, skip, both, cancel = (bytes([n, 0]) for n in range(4))
    for choice, after in ((skip, [b"old"]), (both, [b"new", b"old"]), (cancel, [b"old"]), (replace, [b"new"])):
        shutil.rmtree(into)
        make("q/into/file", b"old")
        channel = server.start(job("copy", into), source)
        kind, payload = server.answer(channel, "question", "done", "failed")
        same("asks", (kind, payload[0]), ("question", 0))
        server.send(channel, "answer", choice)
        made, why = server.end_of(channel)
        same("after", sorted(content(at("q/into/" + n)) for n in os.listdir(into)), after)
        same("failed", why is not None, choice == cancel)
    # Cancelled instead of answered.
    channel = server.start(job("copy", into), source)
    server.answer(channel, "question")
    server.send(channel, "cancel")
    check(server.end_of(channel)[1], "a cancelled job was done")
    for work, paths, text in ((job("rename", name="x"), (source, into), "One item at a time"),
                              (job("upload", into + "/x", 7), (source, into), None)):
        why = server.job(work, *paths)[1]
        check(why and (text is None or why[1] == text), "several at once:", why)


def test_run():
    server = Server()
    folder = make("run/")
    same("runs", server.job(job("run", folder, command=("touch", "made here")), folder), ([], None))
    check(os.path.exists(at("run/made here")), "it ran elsewhere")
    why = server.job(job("run", folder, command=("sh", "-c", "echo oh no >&2; exit 3")), folder)[1]
    check("oh no" in why[1], "it doesn't say what the program said:", why)
    why = server.job(job("run", folder, command=("quoin-no-such-program",)), folder)[1]
    check(why, "a program that isn't there ran")


def alive(pid):
    try:
        with open(f"/proc/{pid}/stat", encoding="ascii", errors="replace") as f:
            return f.read().rsplit(")", 1)[1].split()[0] != "Z"
    except FileNotFoundError:
        return False


def test_goes_away():
    """The window is gone in the middle of jobs: what they ran ends, and temporary files go."""
    for how in ("closed", "misunderstood"):
        server = Server()
        folder = make(f"{how}/")
        make(f"{how}/from/big", bytes(5 * WINDOW))
        make(f"{how}/into/")
        # The C version leaves one behind that doesn't want to end.
        stays = "trap '' TERM; " if ONLY_RUST else ""
        server.start(job("run", folder, command=("sh", "-c", stays + "echo $$ > pid; sleep 60 & wait")), folder)
        copying = server.start(job("copy", at(f"{how}/into"), 7), at(f"{how}/from/big"))
        started = []
        server.lies = {"read": lambda channel, _: server.send(channel, "data", b"some") or started.append(1) or True}
        end = time.monotonic() + SECONDS
        while not (started and os.path.exists(at(f"{how}/pid")) and content(at(f"{how}/pid"))):
            check(time.monotonic() < end, "the jobs don't start")
            is_there = server.has_frame() or select.select([server.process.stdout], [], [], 0.05)[0]
            message = server.receive() if is_there else None
            if message and message[0] & SERVER_BIT:
                server.serve(*message)
        pid = int(content(at(f"{how}/pid")))
        if how == "closed":
            same("status", server.finish(), 0)
        elif ONLY_RUST:
            server.send(3, "done")
            same("status", server.ended(), 3)
        else:
            server.finish()
        same("left over", os.listdir(at(f"{how}/into")), [])
        check(not alive(pid), "what it ran is still running")
        del copying


def test_idle():
    server = Server(env={"GBK_SERVE_IDLE_MS": "300"})
    start = time.monotonic()
    for _ in range(4):
        time.sleep(0.2)
        same("while it's asked", server.ask("ping")[0], "pong")
    same("status", server.ended(), 4)
    check(time.monotonic() - start < 10, "that took long")


def memory(server):
    with open(f"/proc/{server.process.pid}/status", encoding="ascii") as f:
        return int(re.search(r"VmHWM:\s+(\d+)", f.read())[1]) >> 10


def test_slow_window():
    """One that asks for a lot and reads nothing: what waits for it has its limits."""
    folder = make("many/")
    for n in range(20000):
        os.close(os.open(f"{folder}/{'n' * 200}{n}", os.O_CREAT | os.O_WRONLY))
    server, session = Server(), None
    session = server.session()
    for _ in range(16):
        server.send(server.channel(), "list", struct.pack("<Q", session) + string(folder))
    time.sleep(1.5)
    check(memory(server) < 40, "it holds", memory(server), "MiB for a window that doesn't read")
    server.send(server.channel(), "ping")
    same("still hears", server.answer(server.next)[0], "pong")
    same("status", server.finish(), 0)


def test_old_kernel():
    """Its C library comes with it, so nothing else would keep it from an old Linux."""
    p = subprocess.run(["setarch", "--uname-2.6", SERVE], stdin=subprocess.DEVNULL, capture_output=True,
                       text=True, check=False)
    same("status and greeting", (p.returncode, p.stdout), (1, ""))
    check("needs 5.8 or newer" in p.stderr, "it says:", p.stderr)


def test_few_files():
    """Out of files and threads: refused, not broken."""
    folder = make("few/")
    server = Server()
    resource.prlimit(server.process.pid, resource.RLIMIT_NOFILE, (24, 24))
    channels = [server.channel() for _ in range(40)]
    for channel in channels:
        server.send(channel, "watch", string(folder))
    kinds = [server.answer(channel, "scan")[1][0] for channel in channels]
    check(2 in kinds, "none was refused:", kinds)
    for channel in channels:
        server.send(channel, "unwatch")
    time.sleep(0.5)
    same("afterwards", server.ask("get_info", string(folder))[0], "info")
    same("status", server.finish(), 0)


# ---- against the other version ----

class Git:
    """What a `git` that repeats .git/answer says, invented."""
    NAMES = [b"a", b"b c", b"dir", b"dir/x", b"dir/sub/y", b"dir/sub", "ü/ö".encode(), b"\xff\xfe", b"new\nline", b"build"]
    ODD = [b"", b"/a", b"a//b", b"../a", b"a/..", b".", b"a/.", b"a/", b"..."]

    def __init__(self, rng):
        self.rng, self.odd = rng, rng.choice((0, 0, 0.02, 0.1))

    def one(self, good, bad):
        return self.rng.choice(bad if self.rng.random() < self.odd else good)

    def path(self, may_be_folder=False):
        path = self.one(self.NAMES, self.ODD)
        return path + b"/" if may_be_folder and self.rng.random() < 0.5 else path

    def record(self):
        kind = self.rng.choice(b"12u?!##")
        letters = bytes([self.one(b".MTADRCU", b"m? "), self.one(b".MTADRCU", b"x\n")])
        words = lambda n: b" ".join([self.one([b"N...", b"100644", b"abcd"], [b"", b"x"]) for _ in range(n)])
        if kind == ord("#"):
            return b"# " + self.one([
                b"branch.oid " + self.one([b"1234567890abcdef" * 4, b"abcd", b"(initial)"], [b"abc", b"xyzw", b"a" * 65]),
                b"branch.head " + self.one([b"main", b"(detached)", "ü ↑".encode(), b"\xff", b"h" * 1100], [b""]),
                b"branch.upstream " + self.one([b"origin/main", b"\xff/x"], [b""]),
                b"branch.ab " + self.one([b"+0 -0", b"+3 -0", b"+0 -4294967295", b"+12 -7"],
                                         [b"+1", b"-1 +1", b"+ -", b"+1 -4294967296", b"+1 -1 x", b"+1  -1", b"+-1 -1"]),
                b"stash 3"], [b"", b"branch.oid", b"branch.ab", b"odd header"])
        if kind in b"?!":
            return bytes([kind]) + b" " + self.path(True)
        count = {ord("1"): 6, ord("2"): 7, ord("u"): 8}[kind]
        record = bytes([kind]) + b" " + letters + b" " + words(count) + b" " + self.path()
        return record + (b"\0" + self.path() if kind == ord("2") else b"")

    def status(self):
        out = b"".join(self.record() + b"\0" for _ in range(self.rng.choice((0, 1, 2, 5, 12, 40))))
        if self.rng.random() < self.odd:
            at_ = self.rng.randrange(len(out) + 1)
            out = self.rng.choice((out[:at_], out[:at_] + bytes([self.rng.randrange(256)]) + out[at_:]))
        return out

    def log(self):
        fields = [self.one([b"abc1234", b""], [b"\xff"]), self.one([b"Ann \xc3\x9c", b"\xff"], [b""]),
                  self.one([b"0", b"1700000000", b"253402300799"], [b"", b"-1", b"x", b"253402300800", b"9" * 30]),
                  self.one([b"Subject", b"\xe2\x86", b"t" * 1100, b""], [b"a\nb"])]
        if self.rng.random() < self.odd:
            fields = fields[:self.rng.randrange(4)]
        return self.one([b"\0".join(fields) + b"\n"], [b"", b"\n", b"\0\0\0"])


def without_access(kind, payload):
    """An answer without the time of the last access, which the other version's reading changes."""
    if kind == "info":
        return payload[:21] + payload[29:]
    if kind == "stated":
        payload = Reader(payload).details()
    if kind in ("stated", "listing"):
        cut = lambda entry: (entry[0], entry[1][:8] + entry[1][9:], entry[2])
        return cut(payload) if kind == "stated" else sorted(cut(entry) for entry in payload)
    return payload


FAKE_GIT = b"""#!/bin/sh
case " $* " in
*' log '*) exec cat .git/log ;;
*' config '*) cat .git/filters; exit "$(cat .git/filters-status)" ;;
*' status '*) ;;
*) echo "the stand-in for git doesn't know: $*" >&2; touch .git/unknown; exit 3 ;;
esac
cat .git/answer
if [ -e .git/fails ]; then cat .git/fails >&2; exit 1; fi
"""


def git_message(server, channel):
    """What a watch says of git: all parts of it, in order."""
    names, head = [], None
    while True:
        _, payload = server.answer(channel, "git")
        r = Reader(payload)
        flags, others = r.take("BB")
        texts = [r.string() for bit in (1, 8, 16) if flags & bit]
        names += [(r.string(), r.take("B")) for _ in range(r.take("I"))]
        head = head or (flags & ~32, others, texts)
        if not flags & 32:
            return head, sorted(names)


def invent(rng):
    """One question about git, and all that a stand-in for git says to it."""
    git = Git(rng)
    case = {"answer": git.status(), "log": git.log(), "filters": b"", "filters-status": b"1", "fails": None}
    # As a real one: nothing, and 1. Or some, or nonsense.
    if rng.random() < 0.2:
        some = [rng.choice((b"local", b"global", b"system")) + b"\0filter.a.clean" + rng.choice((b"", b"\n", b"\nx"))
                for _ in range(rng.randrange(4))]
        case["filters"] = b"\0".join(some) + rng.choice((b"\0", b"\0", b"", b"\0local\0", b"\0\0"))
        case["filters-status"] = b"%d" % rng.choice((0, 0, 0, 1, 2))
    if rng.random() < 0.05:
        case["fails"] = rng.choice((b"", b"fatal: no\n", b"one\ntwo \xff\n\n"))
    case["folder"] = rng.choice(("", "/dir", "/dir/sub", "/ü", "/build")).encode()
    case["file"] = rng.choice(("", "/a", "/dir", "/dir/x", "/build")).encode()
    return case


# One answer has so many repositories at once, of which so many are also asked about a file: no more at
# once are answered.
REPOSITORIES = 48
FILES_AT_ONCE = 14


def repositories():
    """Folders that the stand-in for git speaks of, and the environment that has it."""
    os.chmod(make("bin/git", FAKE_GIT), 0o755)
    for n in range(REPOSITORIES):
        for rel in ("dir/sub/", "ü/", "build/", ".git/"):
            make(f"repo{n}/{rel}")
        make(f"repo{n}/a"), make(f"repo{n}/dir/x")
    return [at(f"repo{n}") for n in range(REPOSITORIES)], {"PATH": f"{at('bin')}:{os.environ['PATH']}"}


def git_answers(servers_, tops, cases):
    """What each server says to each case: of its folder, and the kind and payload about its file."""
    for top, case in zip(tops, cases):
        for name in ("answer", "log", "filters", "filters-status", "fails"):
            if case[name] is not None:
                with open(f"{top}/.git/{name}", "wb") as f:
                    f.write(case[name])
            elif os.path.exists(f"{top}/.git/{name}"):
                os.remove(f"{top}/.git/{name}")
    channels = []
    for server in servers_:     # each works on its own, at the same time
        asked = []
        for top, case in zip(tops, cases):
            watch, info = server.channel(), server.channel()
            server.send(watch, "watch", string(top + case["folder"].decode()))
            if len(asked) < FILES_AT_ONCE:
                server.send(info, "get_info", string(top + case["file"].decode()))
            asked.append((watch, info))
        channels.append(asked)
    answers = []
    for i in range(len(cases)):
        got = []
        for server, asked in zip(servers_, channels):
            watch, info = asked[i]
            kind, payload = server.answer(info) if i < FILES_AT_ONCE else ("", b"")
            got.append((git_message(server, watch), kind, payload))
            server.send(watch, "unwatch")
        answers.append(got)
    for server in servers_:
        server.waiting.clear()
    check(not any(os.path.exists(f"{top}/.git/unknown") for top in tops), "git was asked something new")
    return answers


def test_same_git():
    """The same words of git's, invented, read by both."""
    seed = int(os.environ.get("SEED", time.time_ns()))
    rng, count, understood = random.Random(seed), 0, 0
    tops, env = repositories()
    pair = [Server(program, env) for program in (REFEREE, SERVE)]
    end = time.monotonic() + float(os.environ.get("SECONDS_EACH", "15"))
    while time.monotonic() < end:
        cases = [invent(rng) for _ in tops]
        for case, answers in zip(cases, git_answers(pair, tops, cases)):
            got = [(folder, kind, without_access(kind, payload)) for folder, kind, payload in answers]
            if got[0] != got[1]:
                raise Wrong(f"SEED={seed}: {case}:\n#   {got[0]!r}\n#   {got[1]!r}")
            count += 1
            understood += not got[0][0][0][0] & 1
    print(f"# SEED={seed}: {count} answers of git, {understood} of them understood")
    check(understood > count / 4, "too few are understood")


# ---- the C version's answers, which outlive it ----

GOLDEN = os.environ.get("GOLDEN") or os.path.join(os.path.dirname(os.path.abspath(__file__)), "../golden/git.txt")
# How many invented ones are kept: about a second of asking, and half a megabyte.
GOLDEN_COUNT = 280
# What only just isn't as git documents it, or only just is: invented ones seldom are.
NEARLY = [b"\0", b"x thing\0", b"?x\0", b"x\0", b"?\0", b"? \0", b"? a", b"#\0", b"# \0", b"# branch.ab +1\0",
          b"1 .X N... 100644 100644 100644 aaaa bbbb a\0", b"1 .M N... 100644 a\0",
          b"1 .M N...  100644 100644 aaaa bbbb a b\0", b"? /etc/passwd\0", b"? a/../b\0", b"? ./a\0", b"? a//b\0",
          b"? a//\0", b"1 .M N... 100644 100644 100644 aaaa bbbb dir/\0",
          b"2 R. N... 100644 100644 100644 aaaa bbbb R100 new\0",
          b"2 R. N... 100644 100644 100644 aaaa bbbb R100 new\0../old\0",
          b"2 R. N... 100644 100644 100644 aaaa bbbb R100 dir/new\0a\0", b"# branch.ab +1 -1 -1\0",
          b"# branch.ab ++1 -1\0", b"# branch.ab +4294967296 -1\0", b"# branch.ab +4294967295 -1\0"]


def git_part(kind, payload):
    """What an answer about a file says of git. The rest is the file's own: tokens, times and owners."""
    if kind != "info":
        return payload
    r = Reader(payload)
    flags = r.take("B")
    r.take("IQIIqqqq")
    for bit in (8, 16, 32):     # the owner, the group, and where a link leads
        if flags & bit:
            r.string()
    return payload[r.at:] if flags & 64 else b""


def golden_answers(program, cases):
    tops, env = repositories()
    server, lines = Server(program, env), []
    for start in range(0, len(cases), FILES_AT_ONCE):
        some = cases[start:start + FILES_AT_ONCE]
        for [(((flags, others, texts), names), kind, payload)] in git_answers([server], tops, some):
            hexes = [text.hex() for text in texts], [[name.hex(), state] for name, state in names]
            lines.append(json.dumps([flags, others, *hexes, kind, git_part(kind, payload).hex()]))
    return lines


def write_golden():
    """Asks the C version, $SERVE_REFEREE."""
    rng = random.Random(1)
    plain = {"log": b"abc1234\0Ann\x001700000000\0Subject\n", "filters": b"", "filters-status": b"1", "fails": None,
             "folder": b"", "file": b"/a"}
    cases = [{**plain, "answer": answer} for answer in NEARLY] + [invent(rng) for _ in range(GOLDEN_COUNT)]
    with open(GOLDEN, "w", encoding="ascii") as f:
        for case, line in zip(cases, golden_answers(REFEREE, cases)):
            f.write(json.dumps({name: value if value is None else value.hex() for name, value in case.items()}))
            f.write(f"\n{line}\n")


def test_golden_git():
    """The words of git's that the C version was given, and what it made of them."""
    with open(GOLDEN, encoding="ascii") as f:
        lines = f.read().splitlines()
    cases = [{name: value if value is None else bytes.fromhex(value) for name, value in json.loads(line).items()}
             for line in lines[::2]]
    check(len(cases) == len(NEARLY) + GOLDEN_COUNT, "cases are missing:", len(cases))
    for case, want, got in zip(cases, lines[1::2], golden_answers(SERVE, cases)):
        check(got == want, f"{case}:\n#   {want}\n#   {got}")
    print(f"# {len(cases)} answers of git")


def test_same_answers():
    """Every kind of question about every kind of file."""
    says = [subprocess.run([p, "--version"], capture_output=True, text=True, check=True).stdout
            for p in (REFEREE, SERVE)]
    check("Rust" not in says[0] and "Rust" in says[1], "not the C and the Rust version:", says)
    folder = make("same/")
    make("same/plain", b"x" * 5000), make("same/empty"), make("same/sub/x")
    make("same/\udcff\udcfe")
    os.chmod(at("same/empty"), 0o4755)
    os.link(at("same/plain"), at("same/hard"))
    for name, target in (("to-file", "plain"), ("to-folder", "sub"), ("dangling", "nowhere"), ("loop", "loop")):
        os.symlink(target, at("same/" + name))
    os.mkfifo(at("same/pipe"))
    listener = socket.socket(socket.AF_UNIX)
    listener.bind(at("same/socket"))
    make("same/locked/")
    os.chmod(at("same/locked"), 0)
    os.utime(at("same/plain"), ns=(-1, -1_500_000_000))
    real = make("same/real/")
    git = lambda *a: subprocess.run(["git", "-C", real, "-c", "user.name=Ann", "-c", "user.email=a@example.com", *a],
                                    check=True, capture_output=True)
    git("init", "-q", "-b", "main")
    make("same/real/kept", b"1"), make("same/real/changed", b"1"), make("same/real/.gitignore", b"ignored\n")
    git("add", "."), git("commit", "-q", "-m", "First")
    make("same/real/changed", b"2"), make("same/real/new"), make("same/real/ignored"), make("same/real/s/x")
    paths = [folder + "/" + n for n in os.listdir(folder)] + [folder, "/", "/usr", "/dev/null", "/proc",
             "/proc/version", at("missing"), folder + "/plain/x", folder + "/", folder + "/sub/../plain"]
    paths += [real + "/" + n for n in os.listdir(real)]
    answers = []
    for program in (REFEREE, SERVE):
        server = Server(program)
        session = server.session()
        got = {}
        request = lambda path: struct.pack("<Q", session) + string(path)
        for path in paths:
            for kind, payload in (("get_info", string(path)), ("resolve", string(path)), ("lstat", request(path))):
                if path.startswith("/proc") and kind != "resolve":
                    continue        # never the same twice
                answer = server.ask(kind, payload)
                got[path, kind] = answer[0], without_access(*answer)
            if path != "/" and not path.startswith("/proc"):
                kind, entries = server.list(session, path)
                got[path, "list"] = kind, without_access(kind, entries)
            if path == "/" or path.startswith("/proc"):
                continue
            channel = server.channel()
            server.send(channel, "read", request(path) + struct.pack("<I", WINDOW))
            got[path, "read"] = server.answer(channel)
        answers.append(got)
    listener.close()
    os.chmod(at("same/locked"), 0o755)
    bad = []
    for question, wanted in answers[0].items():
        got = answers[1][question]
        # Of what is no file, the C version only says "Invalid argument"; a folder with a slash after its
        # path, that there is no such file.
        is_known = (question[0] == folder + "/" and wanted[0] == "failed" and got[0] in ("stated", "listing")
                    or question[1] == "read" and got[0] == wanted[0] == "failed"
                    and failure(got[1])[1] == "It is no longer a file")
        if got != wanted and not is_known:
            bad.append(f"{question}: {got!r}, not {wanted!r}"[:700])
    check(not bad, "\n# ".join(bad))
    print(f"# {len(answers[0])} answers")


def main():
    global root
    tests = [test_greeting, test_shell, test_misunderstood, test_busy, test_sessions, test_window_reads,
             test_copy_from_the_window, test_lying_window, test_questions, test_run, test_goes_away, test_idle, test_golden_git]
    if ONLY_RUST:
        tests += [test_slow_window, test_few_files, test_old_kernel]
    if REFEREE:
        tests += [test_same_answers, test_same_git]
    tests = [t for t in tests if t.__name__.removeprefix("test_").replace("_", "-") in sys.argv[1:] or not sys.argv[1:]]
    os.environ["HOME"] = make("home/")
    signal.signal(signal.SIGPIPE, signal.SIG_IGN)
    if sys.argv[1:] == ["--write"]:
        write_golden()
        shutil.rmtree(SESSION, ignore_errors=True)
        return 0
    print(f"1..{len(tests)}")
    bad = 0
    for number, test in enumerate(tests, 1):
        name = test.__name__.removeprefix("test_").replace("_", "-")
        root = os.path.join(SESSION, name)
        os.makedirs(root)
        try:
            test()
            print(f"ok {number} {name}", flush=True)
        except (Wrong, OSError, subprocess.SubprocessError, struct.error) as why:
            bad += 1
            print(f"not ok {number} {name}\n# {type(why).__name__} {str(why)[:6000]}", flush=True)
        for server in servers:
            server.process.kill()
            server.process.wait()
        servers.clear()
    subprocess.run(["chmod", "-R", "u+rwx", SESSION], check=False)
    shutil.rmtree(SESSION, ignore_errors=True)
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
