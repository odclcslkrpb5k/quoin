#!/usr/bin/env python3
"""File operations judged from outside, through $FILEOPS_DRIVER (tests/fileops-driver.c says how
it is spoken to), in whatever language that is written. The driver waits at every question, so
a test changes files in the middle of an operation simply by doing it before answering.
Prints TAP."""

import calendar
import os
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import threading
import time

DRIVER = os.environ["FILEOPS_DRIVER"]
ONLY_RUST = "ONLY_RUST" in os.environ       # with what the C version doesn't do any more
ALWAYS = os.environ.get("FILEOPS_OPTIONS", "").split()       # for the driver, in every test
SECONDS = 60
SESSION = tempfile.mkdtemp(prefix="quoin-fileops-")
DATA = os.path.join(SESSION, "data")
OLD = (1_000_000_000_000_000_005, 1_100_000_000_000_000_123)     # access, change of contents
root = SESSION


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


def make(rel, content=""):
    """A file with `content`, or a folder when `rel` ends in a slash."""
    if rel.endswith("/"):
        os.makedirs(at(rel), exist_ok=True)
        return at(rel[:-1])
    os.makedirs(os.path.dirname(at(rel)), exist_ok=True)
    with open(at(rel), "w", encoding="utf-8") as f:
        f.write(content)
    return at(rel)


def append(path, text="+later"):
    with open(path, "a", encoding="utf-8") as f:
        f.write(text)


def content(rel):
    try:
        with open(at(rel), encoding="utf-8") as f:
            return f.read()
    except FileNotFoundError:
        return None


def holds(want):
    """{path: contents, None for "isn't there"}: exactly so."""
    for rel, text in want.items():
        same(rel, content(rel) if os.path.lexists(at(rel)) else None, text)


def mode(rel):
    return stat.S_IMODE(os.lstat(at(rel)).st_mode)


def no_leftovers(*folders):
    for folder in folders:
        for _, dirs, files in os.walk(at(folder)):
            check(not [n for n in dirs + files if n.startswith(".gbk-tmp-")], "a temporary file in", folder)


# ---- the driver ----

def unescape(text):
    def one(m):
        c = m[1]
        return bytes([int(c, 8)]) if c[:1].isdigit() else {
            b"n": b"\n", b"t": b"\t", b"r": b"\r", b"b": b"\b", b"f": b"\f", b"v": b"\v"}.get(c, c)
    return os.fsdecode(re.sub(rb"\\([0-7]{1,3}|.)", one, text))


class Done:
    def __init__(self):
        self.asked, self.created, self.values = [], [], {}
        self.token = self.flushes = self.ok = self.code = None

    def count(self, kind):
        return sum(1 for q in self.asked if q[0] == kind)


def drive(*args, conflict=None, error=None, untrashable=None, progress=None, upload=None,
          other_disk=False, flush_fails=False):
    """Run the driver. Each question is answered by its argument: a word, or a function given the
    question's fields. A question nobody expected fails the test."""
    options = ALWAYS + (["--other-disk"] if other_disk else []) + (["--flush-fails"] if flush_fails else [])
    options += ["--step"] if progress else []
    answers = {"conflict?": conflict, "error?": error, "untrashable?": untrashable,
               "progress?": progress, "upload?": upload}
    done = Done()
    env = {**os.environ, "XDG_DATA_HOME": DATA, "LC_ALL": "C.UTF-8"}
    with subprocess.Popen([DRIVER, *options, *args], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE, env=env) as p:
        late = threading.Timer(SECONDS, p.kill)
        late.start()
        try:
            for raw in p.stdout:
                check(done.ok is None, "a line after the last:", raw)
                word, *fields = [unescape(f) for f in raw.rstrip(b"\n").split(b"\t")]
                if word.endswith("?"):
                    done.asked.append((word[:-1], *fields))
                    reply = answers[word]
                    check(reply is not None, "unexpected:", word, fields)
                    p.stdin.write(((reply(*fields) if callable(reply) else reply) + "\n").encode())
                    p.stdin.flush()
                elif word == "created":
                    done.created.append(fields[0])
                elif word == "value":
                    done.values[fields[0]] = fields[1]
                elif word == "token":
                    done.token = fields[0]
                elif word == "flushes":
                    done.flushes = int(fields[0])
                elif word == "ok":
                    done.ok = True
                elif word == "failed":
                    done.ok, done.code = False, fields[0]
                else:
                    raise Wrong(f"not a line it may print: {raw!r}")
            stderr = p.stderr.read().decode(errors="replace")
            p.wait()
        except BaseException:
            p.kill()
            raise
        finally:
            late.cancel()
    check(p.returncode == 0 and done.ok is not None, args[0], "ended with", p.returncode, stderr[-1500:])
    return done


def works(*args, **how):
    done = drive(*args, **how)
    check(done.ok, args[0], "failed:", done.code, done.asked)
    return done


def fails(code, *args, **how):
    done = drive(*args, **how)
    check(not done.ok, args[0], "worked")
    if code:
        same(f"{args[0]}'s error", done.code, code)
    return done


# ---- the tests ----

def test_copy_tree():
    make("src/a.txt", "A")
    make("src/dir/b.txt", "B")
    make("src/dir/deeper/c.txt", "C")
    make("dst/")
    os.symlink("a.txt", at("src/link"))
    os.chmod(at("src/a.txt"), 0o751)
    done = works("copy", at("dst"), at("src/a.txt"), at("src/dir"), at("src/link"), progress="go")
    same("created", done.created, ["a.txt", "dir", "link"])
    holds({"dst/a.txt": "A", "dst/dir/b.txt": "B", "dst/dir/deeper/c.txt": "C", "src/a.txt": "A"})
    same("mode", mode("dst/a.txt"), 0o751)
    same("the link", os.readlink(at("dst/link")), "a.txt")
    check(done.count("progress") > 0, "no progress reported")


def test_awkward_names():
    names = ["new\nline", "tab\there", " spaces ", "-rf", "back\\slash", "日本", os.fsdecode(b"not \xff utf8"),
             "x" * 255]
    for name in names:
        make("src/" + name, name if name.isprintable() else "x")
    make("dst/")
    done = works("copy", at("dst"), *[at("src/" + n) for n in names])
    same("created", done.created, names)
    same("copied", sorted(os.listdir(at("dst"))), sorted(names))
    works("move", at("dst"), *[at("src/" + n) for n in names], conflict="all replace", other_disk=True)
    same("left", os.listdir(at("src")), [])
    works("delete", *[at("dst/" + n) for n in names])
    same("left", os.listdir(at("dst")), [])


def test_copy_conflicts():
    f = make("src/f.txt", "new")
    make("dst/f.txt", "old")
    same("asked", works("copy", at("dst"), f, conflict="skip").asked,
         [("conflict", f, at("dst/f.txt"), "file")])
    holds({"dst/f.txt": "old"})
    same("created", works("copy", at("dst"), f, conflict="both").created, ["f (1).txt"])
    holds({"dst/f.txt": "old", "dst/f (1).txt": "new"})
    works("copy", at("dst"), f, conflict="replace")
    holds({"dst/f.txt": "new"})
    make("src/f.txt", "newer")
    fails(None, "copy", at("dst"), f, conflict="cancel")
    holds({"dst/f.txt": "new", "src/f.txt": "newer"})
    no_leftovers("dst")


def test_copy_merge_apply_all():
    make("src/d/one", "1")
    make("src/d/two", "2")
    make("dst/d/one", "old1")
    make("dst/d/two", "old2")
    make("dst/d/keep", "k")
    done = works("copy", at("dst"), at("src/d"), conflict="all replace")
    same("asked", done.asked, [("conflict", at("src/d"), at("dst/d"), "folder")])
    holds({"dst/d/one": "1", "dst/d/two": "2", "dst/d/keep": "k"})
    same("asked one by one", works("copy", at("dst"), at("src/d"), conflict="replace").count("conflict"), 3)


def test_onto_and_into_itself():
    x = make("here/x.txt", "X")
    make("here/sub/")
    works("copy", at("here"), x)        # pasted where it is: a second one, no question
    holds({"here/x.txt": "X", "here/x (1).txt": "X"})
    for kind, dest in (("copy", "here/sub"), ("move", "here/sub"), ("copy", "here")):
        for elsewhere in (False, True):
            fails(None, kind, at(dest), at("here"), other_disk=elsewhere)
    holds({"here/x.txt": "X"})
    same("inside", os.listdir(at("here/sub")), [])


def test_move():
    m = make("src/m.txt", "M")
    make("src/md/inner", "I")
    make("dst/")
    same("created", works("move", at("dst"), m, at("src/md")).created, ["m.txt", "md"])
    holds({"src/m.txt": None, "src/md": None, "dst/m.txt": "M", "dst/md/inner": "I"})
    make("src/m.txt", "M2")
    works("move", at("dst"), m, conflict="both")
    holds({"src/m.txt": None, "dst/m.txt": "M", "dst/m (1).txt": "M2"})
    make("src/m.txt", "M3")
    works("move", at("dst"), m, conflict="skip")
    holds({"src/m.txt": "M3", "dst/m.txt": "M"})
    works("move", at("dst"), m, conflict="replace")
    holds({"src/m.txt": None, "dst/m.txt": "M3"})


def test_move_across_disks():
    make("src/f.txt", "F")
    make("src/d/inner", "I")
    make("src/r.txt", "new")
    make("dst/r.txt", "old")
    done = works("move", at("dst"), at("src/f.txt"), at("src/d"), at("src/r.txt"), conflict="replace",
                 other_disk=True)
    same("flushes: one for each item, before its original goes", done.flushes, 3)
    holds({"src/f.txt": None, "src/d": None, "src/r.txt": None,
           "dst/f.txt": "F", "dst/d/inner": "I", "dst/r.txt": "new"})
    # The copy can't be made durable: it stays, and so does the original.
    make("src/g.txt", "G")
    make("src/h.txt", "H")
    make("dst/h.txt", "old")
    done = works("move", at("dst"), at("src/g.txt"), at("src/h.txt"), conflict="replace", error="skip",
                 other_disk=True, flush_fails=True)
    same("errors", done.count("error"), 2)
    holds({"src/g.txt": "G", "dst/g.txt": "G", "src/h.txt": "H", "dst/h.txt": "H"})


def test_one_answer_is_for_one_file():
    """"Replace" for one file says nothing about the next, on one disk or across two."""
    for elsewhere in (False, True):
        for kind in ("copy", "move"):
            here = f"{kind}{elsewhere}/"
            for name in ("a", "b", "c"):
                make(here + "src/" + name, "new")
                make(here + "dst/" + name, "old")
            answers = iter(("replace", "skip", "replace"))
            done = works(kind, at(here + "dst"), *[at(here + "src/" + n) for n in ("a", "b", "c")],
                         conflict=lambda *_, a=answers: next(a), other_disk=elsewhere)
            same(here + " questions", done.count("conflict"), 3)
            holds({here + "dst/a": "new", here + "dst/b": "old", here + "dst/c": "new",
                   here + "src/b": "new"})


def test_appears_meanwhile():
    """A file of the same name appears while the copy is being made: it is never overwritten."""
    for kind in ("copy", "move"):
        ours = "ours" * (1 << 20)        # big enough for a report with some of it copied
        source = make(f"src/{kind}", ours)
        make("dst/")
        made = []

        def appear(copied, *_, k=kind, m=made):
            if int(copied) > 0 and not m:       # by now the name was looked at, and was free
                m.append(make(f"dst/{k}", "theirs"))
            return "go"
        done = drive(kind, at("dst"), source, progress=appear, conflict="skip", error="skip", other_disk=True)
        check(made, "nothing appeared during the", kind)
        check(done.count("conflict") + done.count("error") > 0, "nothing was asked or said")
        same("theirs", content(f"dst/{kind}"), "theirs")
        check(content(f"src/{kind}") == ours, "the original is gone")
        no_leftovers("dst")


def test_move_keeps_what_changed():
    """What was written after the copy was made is only in the original: that is kept, and said."""
    make("dst/")
    for name, text in (("a", "one"), ("b", "two"), ("sub/c", "three")):
        make("src/busy/" + name, text)
    copied = []

    def meanwhile(_done, _total, path):     # once a second file is being copied, the first one has been
        if os.path.isfile(path) and path not in copied:
            copied.append(path)
            if len(copied) == 2:
                append(copied[0])
                make("src/busy/late", "late")
        return "go"
    done = works("move", at("dst"), at("src/busy"), progress=meanwhile, error="skip", other_disk=True)
    check(len(copied) >= 2, "nothing was changed during the move")
    with open(copied[0], encoding="utf-8") as f:
        check(f.read().endswith("+later"), "what was added is lost")
    holds({"src/busy/late": "late", "dst/busy/sub/c": "three"})
    same("errors", done.count("error"), 1)
    same("originals left", [os.path.exists(at("src/busy/" + n)) for n in ("a", "b", "sub/c")].count(True), 1)

    # One file over another, changed while it is being copied.
    r = make("src/r", "new")
    make("dst/r", "old")
    changed = []

    def once(_done, _total, path):
        if path == r and not changed:
            changed.append(append(r))
        return "go"
    done = works("move", at("dst"), r, conflict="replace", progress=once, error="skip", other_disk=True)
    check(changed, "nothing was changed during the move")
    holds({"src/r": "new+later"})
    same("errors", done.count("error"), 1)

    # Written while the question about it is on screen: that is what must arrive.
    q = make("src/q", "before")
    make("dst/q", "old")
    done = works("move", at("dst"), q, other_disk=True, error="skip",
                 conflict=lambda *_: append(q, "+asked") or "replace")
    survivors = {content("src/q"), content("dst/q")}
    check("before+asked" in survivors, "what was added is lost:", survivors)

    # Hard links to one file: taking one away changes the other's times, not its contents.
    make("src/pair/x", "same")
    os.link(at("src/pair/x"), at("src/pair/y"))
    works("move", at("dst"), at("src/pair"), other_disk=True)
    holds({"src/pair": None, "dst/pair/x": "same", "dst/pair/y": "same"})


def test_move_failed_replace_keeps_both():
    secret = make("src/secret", "only copy")
    make("dst/secret", "old")
    os.chmod(secret, 0)                      # can't be read, so can't be copied
    done = works("move", at("dst"), secret, conflict="replace", error="skip", other_disk=True)
    same("errors", done.count("error"), 1)
    os.chmod(secret, 0o600)
    holds({"src/secret": "only copy", "dst/secret": "old"})
    # A link replacing a file is moved as a link, after one question.
    make("dst/l", "old")
    os.symlink("nowhere", at("src/l"))
    done = works("move", at("dst"), at("src/l"), conflict="replace", other_disk=True)
    same("questions", done.count("conflict"), 1)
    check(not os.path.lexists(at("src/l")), "the link is still there")
    same("the link", os.readlink(at("dst/l")), "nowhere")


def test_delete_does_not_follow_links():
    make("victim/precious.txt", "keep me")
    make("gone/a/b", "x")
    os.symlink(at("victim"), at("gone/a/link"))
    os.symlink(at("victim"), at("direct"))
    works("delete", at("gone"), at("direct"))
    holds({"gone": None, "direct": None, "victim/precious.txt": "keep me"})


def test_trash():
    works("trash", make("t/gone.txt", "bye"))
    holds({"t/gone.txt": None})
    with open(os.path.join(DATA, "Trash", "files", "gone.txt"), encoding="utf-8") as f:
        same("in the trash", f.read(), "bye")
    with open(os.path.join(DATA, "Trash", "info", "gone.txt.trashinfo"), encoding="utf-8") as f:
        check(f"Path={at('t/gone.txt')}\n" in f.read(), "where it came from isn't recorded")


def test_no_trash():
    """The system's own mounts have none: it asks before it deletes for good."""
    if not os.access("/dev/shm", os.W_OK) or os.stat("/dev/shm").st_dev == os.stat(SESSION).st_dev:
        print("# no other mount to try")
        return
    with tempfile.TemporaryDirectory(dir="/dev/shm") as elsewhere:
        path = os.path.join(elsewhere, "f")
        for answer, there in (("keep", True), ("delete", False)):
            make(path, "x")
            same("asked", works("trash", path, untrashable=answer).asked, [("untrashable", path)])
            same(answer, os.path.exists(path), there)


def test_too_deep():
    """A tree of 600 folders in each other is refused in words; one of 500 is copied and deleted."""
    make("dst/")
    for levels, error in ((500, None), (600, "skip")):
        top = make(f"deep{levels}/")
        here = os.open(top, os.O_RDONLY)
        for _ in range(levels):
            os.mkdir("d", dir_fd=here)
            here, above = os.open("d", os.O_RDONLY, dir_fd=here), here
            os.close(above)
        os.close(here)
        done = works("copy", at("dst"), top, error=error)
        same("errors", done.count("error"), 1 if error else 0)
        if not error:
            works("delete", top)
            check(not os.path.exists(top), "still there")
        else:
            check(works("delete", top, error=error).count("error") > 0, "deleted without a word")
    shutil.rmtree(at("dst"))


def test_error_codes():
    """The numbers go between two machines, so every version must have the same."""
    golden = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "golden", "errors.txt")
    with open(golden, encoding="utf-8") as f:
        want = dict(line.rstrip("\n").split(" ", 1) for line in f if not line.startswith("#"))
    same("errors", works("errors").values, want)


def test_errors_and_cancel():
    make("src/ok1", "1")
    make("src/ok2", "2")
    make("dst/")
    make("src/secret", "s")
    os.chmod(at("src/secret"), 0)
    done = works("copy", at("dst"), at("src/secret"), error="skip")
    same("said to be made, but failed", done.created, [])
    done = works("copy", at("dst"), at("src/missing"), at("src/ok1"), at("src/ok2"), error="skip")
    same("asked", [q[:3] for q in done.asked], [("error", at("src/missing"), "not-found")])
    holds({"dst/ok1": "1", "dst/ok2": "2"})
    make("dst2/")
    fails(None, "copy", at("dst2"), at("src/missing"), at("src/ok1"), error="cancel")
    same("after cancelling", os.listdir(at("dst2")), [])
    # Cancelled in the middle of a big file: nothing of it is left, and a move keeps the original.
    with open(at("src/big"), "wb") as f:
        f.truncate(64 << 20)
    for kind in ("copy", "move"):
        reports = []

        def third(done_, total, _path):
            reports.append((int(done_), int(total)))
            return "cancel" if len(reports) == 3 else "go"
        fails("cancelled", kind, at("dst2"), at("src/big"), progress=third, other_disk=True)
        same("reports before it stopped", len(reports), 3)
        check(reports[-1][0] < 64 << 20, "cancelled too late to show anything:", reports)
        same("after cancelling", os.listdir(at("dst2")), [])
        same("the original", os.path.getsize(at("src/big")), 64 << 20)


def test_rename():
    a = make("r/a.txt", "A")
    make("r/b.txt", "B")
    fails("exists", "rename", a, "b.txt")
    for name in ("x/y", "..", ".", ""):
        fails("invalid-filename", "rename", a, name)
    holds({"r/a.txt": "A", "r/b.txt": "B"})
    works("rename", a, "c.txt")
    holds({"r/a.txt": None, "r/c.txt": "A"})


def test_names():
    for name in ("x.tar.gz", "x (1).tar.gz", ".bashrc"):
        make("n/" + name)
    for name, want in (("x.tar.gz", "x (2).tar.gz"), (".bashrc", ".bashrc (1)"), ("plain", "plain (1)")):
        same("free name", works("free-name", at("n"), name).values, {"name": want})
    for name, want in (("a.txt", "a (3).txt"), ("x.tar.gz", "x (3).tar.gz"), (".bashrc", ".bashrc (3)"),
                       ("New Folder", "New Folder (3)"), ("", " (3)"), ("a.", "a (3).")):
        same("numbered name", works("numbered-name", name, "3").values, {"name": want})


def test_copy_keeps_metadata():
    f = make("m/src/f.txt", "data")
    sub = make("m/src/sub/")
    make("m/dst/")
    os.chmod(f, 0o751)
    os.chmod(sub, 0o2750)
    os.link(f, at("m/src/hard.txt"))
    os.symlink("f.txt", at("m/src/link"))
    os.mkfifo(at("m/src/fifo"))
    os.chmod(at("m/src/fifo"), 0o640)
    try:
        os.setxattr(f, "user.gbk", b"v1")
        os.setxattr(sub, "user.gbk", b"v2")
        xattrs = True
    except OSError:
        xattrs = False
        print("# no user attributes on this filesystem: not checked")
    for rel in ("f.txt", "link", "sub", ""):        # the folder last: the rest touch it
        os.utime(at("m/src/" + rel).rstrip("/"), ns=OLD, follow_symlinks=False)
    for kind in ("copy", "move"):
        make(f"m/{kind}/")
        works(kind, at(f"m/{kind}"), at("m/src"), other_disk=True)
        there = f"m/{kind}/src/"
        copy = os.lstat(at(there + "f.txt"))
        same("mode", mode(there + "f.txt"), 0o751)
        same("times", (copy.st_atime_ns, copy.st_mtime_ns), OLD)
        hard = os.lstat(at(there + "hard.txt"))
        same("still one file", (hard.st_ino, hard.st_nlink), (copy.st_ino, 2))
        same("folder's mode", mode(there + "sub"), 0o2750)
        for rel in ("sub", "link", ""):
            same(f"time of {rel or 'the folder'}", os.lstat(at(there + rel).rstrip("/")).st_mtime_ns, OLD[1])
        same("the link", os.readlink(at(there + "link")), "f.txt")
        check(stat.S_ISFIFO(os.lstat(at(there + "fifo")).st_mode), "the fifo isn't one")
        same("the fifo's mode", mode(there + "fifo"), 0o640)
        if xattrs:
            same("attribute", os.getxattr(at(there + "f.txt"), "user.gbk"), b"v1")
            same("folder's attribute", os.getxattr(at(there + "sub"), "user.gbk"), b"v2")


def test_strange_times():
    """Before 1970, with a fraction of a second; and later than 64 bits of nanoseconds can say."""
    old = make("s/old", "old")
    os.utime(old, ns=(-1_500_000_000, -2_000_000_001))
    far = make("s/far", "far")
    os.utime(far, (10_413_792_000, 10_413_792_000))
    for kind in ("copy", "move"):
        make(f"{kind}/")
        same("made", works(kind, at(kind), old, far, other_disk=True).created, ["old", "far"])
        there = os.stat(at(f"{kind}/old"))
        same("times", (there.st_atime_ns, there.st_mtime_ns), (-1_500_000_000, -2_000_000_001))
        check(os.stat(at(f"{kind}/far")).st_mtime > 9_000_000_000, "the far one isn't")


def test_failed_copy_is_nobodys_first():
    """Two names of one file that can't be read, the first of them over an old file: the second isn't
    made from the first one's copy, because there is none, only the old file."""
    for kind in ("copy", "move"):
        x = make(f"{kind}/src/x", "new")
        os.link(x, at(f"{kind}/src/y"))
        make(f"{kind}/dst/x", "old")
        os.chmod(x, 0)
        done = works(kind, at(f"{kind}/dst"), x, at(f"{kind}/src/y"), conflict="replace", error="skip",
                     other_disk=True)
        same("errors", done.count("error"), 2)
        os.chmod(x, 0o600)
        holds({f"{kind}/dst/x": "old", f"{kind}/dst/y": None, f"{kind}/src/x": "new",
               f"{kind}/src/y": "new"})


def test_a_link_never_replaces_its_file():
    for kind, elsewhere in (("copy", False), ("move", False), ("move", True)):
        top = f"{kind}{elsewhere}/"
        make(top + "d/f", "X")
        make(top + "d/other", "O")
        os.symlink("d/f", at(top + "f"))
        done = works(kind, at(top + "d"), at(top + "f"), conflict="replace", error="skip",
                     other_disk=elsewhere)
        same("errors", done.count("error"), 1)
        # In a folder that is merged, with one answer for all.
        make(top + "tree/d/")
        os.symlink("../../d/f", at(top + "tree/d/f"))
        make(top + "tree/d/new", "N")
        done = works(kind, at(top), at(top + "tree/d"), conflict="all replace", error="skip",
                     other_disk=elsewhere)
        same("errors", done.count("error"), 1)
        check(not os.path.islink(at(top + "d/f")), "the file is a link")
        check(os.path.islink(at(top + "f")) and os.path.islink(at(top + "tree/d/f")), "a link is gone")
        holds({top + "d/f": "X", top + "d/new": "N"})
        # A link to something else may.
        os.symlink("d/other", at(top + "g"))
        make(top + "d/g", "old")
        works(kind, at(top + "d"), at(top + "g"), conflict="replace", other_disk=elsewhere)
        same("the link", os.readlink(at(top + "d/g")), "d/other")


def test_a_replaced_copy_is_nobodys_first():
    """d1/a and d1/b are one file. The copy of d1/a is replaced by d2/a, so b isn't made from it."""
    for elsewhere in (False, True):
        top = f"r{elsewhere}/"
        a = make(top + "d1/a", "A")
        for name in ("b", "c"):
            os.link(a, at(top + "d1/" + name))
        make(top + "d2/a", "B")
        make(top + "t/")
        sources = [at(top + rel) for rel in ("d1/a", "d2/a", "d1/b", "d1/c")]
        works("move" if elsewhere else "copy", at(top + "t"), *sources, conflict="replace",
              other_disk=elsewhere)
        holds({top + "t/a": "B", top + "t/b": "A", top + "t/c": "A"})
        if not elsewhere:       # there each original goes before the next, and the last has one name
            same("still one file", os.stat(at(top + "t/b")).st_ino, os.stat(at(top + "t/c")).st_ino)


def test_a_file_is_not_its_other_name():
    if not ONLY_RUST:
        return
    a = make("h/a", "A")
    os.link(a, at("h/b"))
    make("h/sub/")
    os.link(a, at("h/sub/a"))
    fails("exists", "rename", a, "b")
    same("errors", works("move", at("h/sub"), a, error="skip").count("error"), 1)
    same("already there", works("move", at("h"), a).asked, [])
    holds({"h/a": "A", "h/b": "A", "h/sub/a": "A"})


def disks():
    """What compose.yaml mounts for these tests, emptied. Without it they fail: a check that is passed
    over looks like one that passed."""
    check(os.path.ismount("/disks/stick"), "no /disks here: run it with the mounts of compose.yaml")
    for top in ("/disks/stick", "/disks/data/A/sub", "/disks/data/A", "/disks/data/mine/theirs", "/disks/data/mine",
                "/disks/data"):
        for name in os.listdir(top):
            path = os.path.join(top, name)
            if path in ("/disks/data/A", "/disks/data/A/sub", "/disks/data/mine", "/disks/data/mine/theirs"):
                continue
            if os.path.isdir(path) and not os.path.islink(path):
                shutil.rmtree(path)
            else:
                os.unlink(path)


def test_what_is_mounted():
    """A folder seen in two places, a part of it in a third, and a disk in a folder."""
    if not ONLY_RUST:
        return
    disks()
    make("/disks/data/A/f", "F")
    for kind in ("copy", "move"):
        fails(None, kind, "/disks/bind/A/sub", "/disks/data/A", other_disk=True)
    same("inside", os.listdir("/disks/data/A/sub"), [])
    # A part of the source, mounted elsewhere: no path to it names the source.
    same("errors", works("copy", "/disks/part", "/disks/data/A", error="skip").count("error"), 1)
    same("once", content("/disks/data/A/sub/A/f"), "F")
    check(not os.path.exists("/disks/data/A/sub/A/sub/A"), "copied into itself")
    make("/disks/data/mine/x", "x")
    make("/disks/data/mine/theirs/precious", "P")
    done = works("delete", "/disks/data/mine", error="skip")
    check(any(q[1] == "/disks/data/mine/theirs" for q in done.asked), "nothing was said:", done.asked)
    holds({"/disks/data/mine/theirs/precious": "P", "/disks/data/mine/x": None})


def test_trash_of_other_disks():
    """In a folder of the user's own at the top of the disk, which other programs find, too."""
    if not ONLY_RUST:
        return
    disks()
    stick, uid = "/disks/stick", os.geteuid()
    own, shared = f"{stick}/.Trash-{uid}", f"{stick}/.Trash"

    def goes_to(trash):
        works("trash", make(f"{stick}/d/a b.txt", "bye"))
        holds({f"{stick}/d/a b.txt": None, f"{trash}/files/a b.txt": "bye"})
        note = content(f"{trash}/info/a b.txt.trashinfo")
        check("\nPath=d/a%20b.txt\n" in note, "where it came from isn't recorded:", note)
        same("who may look into it", mode(trash), 0o700)
        shutil.rmtree(trash)

    goes_to(own)
    # One for everybody counts only if nobody can delete what is another's.
    os.mkdir(shared)
    os.chmod(shared, 0o777)
    goes_to(own)
    os.chmod(shared, 0o1777)
    goes_to(f"{shared}/{uid}")
    os.mkdir(f"{stick}/elsewhere")
    os.symlink(f"{stick}/elsewhere", f"{shared}/{uid}")
    goes_to(own)
    same("through a link", os.listdir(f"{stick}/elsewhere"), [])
    # Nowhere to put it: it asks.
    make(own, "a file")
    path = make(f"{stick}/f", "x")
    same("asked", works("trash", path, untrashable="keep").asked, [("untrashable", path)])
    holds({f"{stick}/f": "x"})
    # What the user couldn't empty out of the trash again stays where it is.
    make("/disks/data/mine/theirs/f", "x")
    done = works("trash", "/disks/data/mine", error="skip")
    check(any("Unable to trash child file f" in " ".join(q) for q in done.asked), "it said:", done.asked)
    holds({"/disks/data/mine/theirs/f": "x"})


def test_when_it_was_trashed():
    zone = os.environ.get("TZ")
    try:
        for hours, name in ((5, "ABC5"), (-3, "ABC-3")):
            os.environ["TZ"] = name
            works("trash", make(f"w/{name}", "x"))
            note = content(os.path.join(DATA, "Trash", "info", f"{name}.trashinfo"))
            said = re.search(r"\nDeletionDate=(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d)\n", note)
            check(said, "no date:", note)
            when = calendar.timegm(time.strptime(said[1], "%Y-%m-%dT%H:%M:%S")) + hours * 3600
            check(abs(time.time() - when) < SECONDS, name, "is wrong:", note)
    finally:
        if zone is None:
            os.environ.pop("TZ", None)
        else:
            os.environ["TZ"] = zone


def test_a_folder_is_not_a_file():
    """Neither replaces the other, whatever the answer; and both stay whole."""
    make("k/src/a", "file")
    make("k/src/b/inner", "in a folder")
    make("k/dst/a/inner", "in a folder")
    make("k/dst/b", "file")
    for kind in ("copy", "move"):
        for other in (False, True):
            done = works(kind, at("k/dst"), at("k/src/a"), at("k/src/b"), conflict="replace", error="skip",
                         other_disk=other)
            same("errors", [q[2] for q in done.asked if q[0] == "error"], ["exists", "exists"])
            holds({"k/src/a": "file", "k/src/b/inner": "in a folder",
                   "k/dst/a/inner": "in a folder", "k/dst/b": "file"})
    no_leftovers("k")


def test_a_copy_of_somebody_elses():
    """It is the user's own, so it mustn't run as whoever owned the first one."""
    make("o/")
    # The C version leaves setuid on a copy that is the user's: a fault of its own, gone with it.
    for path in ("/etc/passwd", "/usr/bin/su") if ONLY_RUST else ("/etc/passwd",):
        first = os.stat(path)
        check(first.st_uid != os.geteuid(), path, "is the user's own")
        works("copy", at("o"), path)
        there = os.stat(at("o/" + os.path.basename(path)))
        same("owner", there.st_uid, os.geteuid())
        same("mode", oct(stat.S_IMODE(there.st_mode)), oct(stat.S_IMODE(first.st_mode) & 0o777))
    check(not ONLY_RUST or first.st_mode & stat.S_ISUID, "su isn't setuid here: nothing was tried")


def test_create():
    mask = os.umask(0o022)
    os.umask(mask)
    c = make("c/")
    works("create", "folder", c, "New Folder")
    same("folder's mode", (os.path.isdir(at("c/New Folder")), mode("c/New Folder")), (True, 0o777 & ~mask))
    works("create", "file", c, "New File")
    holds({"c/New File": ""})
    same("file's mode", mode("c/New File"), 0o666 & ~mask)
    make("c/keep.txt", "precious")
    os.symlink("elsewhere", at("c/link"))
    for kind, name in (("file", "keep.txt"), ("folder", "New Folder"), ("folder", "keep.txt"), ("file", "link")):
        fails("exists", "create", kind, c, name)
    holds({"c/keep.txt": "precious", "c/elsewhere": None})
    fails("invalid-filename", "create", "file", c, "a/b")


def test_permissions():
    s = make("p/s.sh", "#!/bin/sh\n")
    for before, turn, after in ((0o640, "on", 0o750), (0o750, "on", 0o750), (0o711, "off", 0o600)):
        os.chmod(s, before)
        works("executable", turn, s)
        same(f"{before:o} {turn}", mode("p/s.sh"), after)
    os.symlink("s.sh", at("p/link"))
    works("executable", "on", at("p/link"))         # what it links to
    same("through a link", mode("p/s.sh"), 0o700)
    d = make("p/d/")
    fails("not-regular-file", "executable", "on", d)
    os.chmod(s, 0o600)
    same("several: asked", works("executable", "on", d, s, error="skip").count("error"), 1)
    same("several: the rest done", mode("p/s.sh"), 0o700)
    os.chmod(d, 0o2755)
    works("permissions", "700", d)
    same("setgid stays", mode("p/d"), 0o2700)
    fails("not-found", "permissions", "644", at("p/gone"))


def test_info():
    f = make("i/f.txt", "hello")
    os.chmod(f, 0o640)
    os.utime(f, ns=OLD)
    want = {"mode": "100640", "link": "no", "size": "5", "uid": str(os.geteuid()), "gid": str(os.getegid()),
            "atime": str(OLD[0]), "mtime": str(OLD[1]), "ctime": str(os.stat(f).st_ctime_ns)}
    same("a file", works("info", f).values, want)
    os.symlink("f.txt", at("i/link"))
    same("a link", works("info", at("i/link")).values, {**want, "link": "yes", "target": "f.txt"})
    os.symlink("nowhere", at("i/bad"))
    got = works("info", at("i/bad")).values
    same("a dangling link", (got["link"], got["target"], got["mode"]), ("dangling", "nowhere", "120777"))
    fails("not-found", "info", at("i/gone"))


def test_upload():
    """An edited file goes back only over what it came from; otherwise it asks."""
    target = make("up/t.txt", "old")
    edited = make("edit/t.txt", "new")
    os.chmod(target, 0o640)
    first = works("upload", target, edited)                      # unchanged there
    same("written", first.created, ["t.txt"])
    holds({"up/t.txt": "new"})
    same("its mode", mode("up/t.txt"), 0o640)
    now = os.stat(target)
    same("its state", first.token, ":".join(str(n) for n in (
        now.st_dev, now.st_ino, now.st_size, now.st_nlink, now.st_mtime_ns, now.st_ctime_ns)))

    base = first.token
    time.sleep(0.02)
    make("up/t.txt", "theirs")
    for answer, written, after in (("skip", [], {"up/t.txt": "theirs"}),
                                   ("both", ["t (1).txt"], {"up/t.txt": "theirs", "up/t (1).txt": "new"}),
                                   ("replace", ["t.txt"], {"up/t.txt": "new"})):
        done = works("upload", target, edited, base, upload=answer)
        same("asked", done.asked, [("upload", target, "changed")])
        same("written", done.created, written)
        holds(after)
    make("up/t.txt", "theirs")
    fails("cancelled", "upload", target, edited, base, upload="cancel")
    holds({"up/t.txt": "theirs"})

    os.link(target, at("up/other-name"))                         # replacing it would separate them
    make("edit/t.txt", "newer")
    same("asked", works("upload", target, edited, upload="replace").asked, [("upload", target, "linked")])
    holds({"up/t.txt": "newer", "up/other-name": "theirs"})

    # Changed again while the question was on screen: asked again, never overwritten unseen.
    make("up/t.txt", "changed before")
    asked = []

    def again(*_):
        asked.append(1)
        if len(asked) == 1:
            time.sleep(0.02)
            make("up/t.txt", "while asked")
        return "replace"
    works("upload", target, edited, base, upload=again)
    same("asked", len(asked), 2)

    os.unlink(target)                                            # gone there: made again
    works("upload", target, edited, base)
    holds({"up/t.txt": "newer"})
    os.unlink(target)
    make("up/t.txt/")
    fails("not-regular-file", "upload", target, edited, base)
    no_leftovers("up")


def main():
    global root
    # Root ignores permissions, which would make several of these tests pass for nothing.
    check(os.geteuid() != 0, "run as root")
    os.umask(0o022)
    os.mkdir(DATA, 0o700)
    tests = [(n, f) for n, f in globals().items() if n.startswith("test_")]
    only = sys.argv[1:]
    failed = 0
    print(f"1..{len(tests)}")
    for number, (name, test) in enumerate(tests, 1):
        label = name.removeprefix("test_").replace("_", "-")
        if only and label not in only:
            print(f"ok {number} {label} # SKIP")
            continue
        root = os.path.join(SESSION, label)
        os.mkdir(root)
        try:
            test()
            print(f"ok {number} {label}", flush=True)
        except Exception as why:        # a test's own bug must fail it as well
            failed += 1
            print(f"not ok {number} {label}", flush=True)
            for text in f"{type(why).__name__}: {why}".splitlines():
                print("# " + text, flush=True)
    return 1 if failed else 0


try:
    sys.exit(main())
finally:
    shutil.rmtree(SESSION)
