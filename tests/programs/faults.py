#!/usr/bin/env python3
"""File operations when the system fails them, through $FILEOPS_DRIVER, under strace. Each operation
is run once to see which system calls it makes; then once for every one of them, with that one
failing (EIO), and once more, killed at that point, like a crash. Whatever happens, nothing may be lost:

- a file moved is whole in its old place or in its new one, and one copied is still there;
- a name never holds half a file, and one that was to be replaced holds the old or the new;
- a failure that costs anything is told, and leaves no temporary file.

The log also shows what no test sees from outside: that new names are taken without replacing, that
deleting never follows a link, and that contents are on the disk before what they replace is gone.
Prints TAP."""

import concurrent.futures
import os
import re
import shutil
import subprocess
import sys
import tempfile

DRIVER = os.environ["FILEOPS_DRIVER"]
SESSION = tempfile.mkdtemp(prefix="quoin-faults-")
SECONDS = 60
WORKERS = min(6, os.cpu_count() or 1)
BIG = "big" * 1000
# Every call that reads or changes files, whichever of them the driver uses.
CALLS = """openat read write copy_file_range fsync syncfs rename renameat renameat2 link linkat symlink
symlinkat mkdir mkdirat mknod mknodat unlink unlinkat rmdir newfstatat statx fstat fstatfs statfs getdents64
fchmod fchmodat chmod fchown fchownat utimensat readlink readlinkat flistxattr llistxattr fgetxattr
lgetxattr fsetxattr lsetxattr""".split()
TELL_NOTHING = {"fchown", "fchownat", "fchmodat", "utimensat", "flistxattr", "llistxattr", "fgetxattr",
                "lgetxattr", "fsetxattr", "lsetxattr"}      # owner, times and attributes: as far as possible


class Wrong(Exception):
    pass


def check(ok, *what):
    if not ok:
        raise Wrong(" ".join(str(w) for w in what))


def make(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        f.write(text)


def read(path):
    try:
        with open(path, encoding="utf-8") as f:
            return f.read()
    except (FileNotFoundError, NotADirectoryError):
        return None


def tree(root):
    """A tree with one of everything."""
    make(f"{root}/src/d/a", "A" + BIG)
    make(f"{root}/src/d/sub/b", "B" + BIG)
    make(f"{root}/src/d/empty", "")
    os.link(f"{root}/src/d/a", f"{root}/src/d/hard")
    os.symlink("a", f"{root}/src/d/link")
    os.mkfifo(f"{root}/src/d/fifo")
    try:
        os.setxattr(f"{root}/src/d/a", "user.gbk", b"v")
    except OSError:
        pass
    make(f"{root}/src/f", "F" + BIG)
    os.makedirs(f"{root}/dst")


def clash(root):
    """The same names on both sides."""
    for name in ("d/a", "d/sub/b", "f"):
        make(f"{root}/src/{name}", "new " + name + BIG)
        make(f"{root}/dst/{name}", "old " + name)
    make(f"{root}/src/d/only", "only" + BIG)


# name, what is there, the driver's arguments ({} is the folder), whether the originals stay,
# whether anything is to be replaced, whether this is a move between disks
OPERATIONS = [
    ("copy", tree, ["copy", "{}/dst", "{}/src/d", "{}/src/f"], True, False, False),
    ("copy-over", clash, ["copy", "{}/dst", "{}/src/d", "{}/src/f"], True, True, False),
    ("move", tree, ["move", "{}/dst", "{}/src/d", "{}/src/f"], False, False, False),
    ("move-over", clash, ["move", "{}/dst", "{}/src/d", "{}/src/f"], False, True, False),
    ("move-far", tree, ["--other-disk", "move", "{}/dst", "{}/src/d", "{}/src/f"], False, False, True),
    ("move-far-over", clash, ["--other-disk", "move", "{}/dst", "{}/src/d", "{}/src/f"], False, True, True),
    ("trash", tree, ["trash", "{}/src/d", "{}/src/f"], False, False, False),
    ("upload", clash, ["upload", "{}/dst/f", "{}/src/f"], True, True, False),
    ("delete", tree, ["delete", "{}/src/d"], False, False, False),
]
ANSWERS = {b"conflict?": b"replace\n", b"error?": b"skip\n", b"untrashable?": b"keep\n", b"upload?": b"replace\n"}


def run(root, args, inject=()):
    """What the driver said, its exit status (None: killed), and the calls it made."""
    log = root + ".log"
    command = ["strace", "-f", "-qq", "-s", "300", "--seccomp-bpf", "-o", log, "-e", "trace=" + ",".join(CALLS),
               *inject, DRIVER, *[a.replace("{}", root) for a in args]]
    env = {**os.environ, "HOME": SESSION, "XDG_DATA_HOME": root + "/data", "LC_ALL": "C.UTF-8"}
    said = []
    with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                          env=env) as p:
        for line in p.stdout:
            word = line.split(b"\t")[0].strip()
            said.append(line)
            if word in ANSWERS:
                try:
                    os.write(p.stdin.fileno(), ANSWERS[word])   # nothing left to be written at the end
                except BrokenPipeError:
                    break
        try:
            p.wait(SECONDS)
        except subprocess.TimeoutExpired:
            p.kill()
            raise Wrong("it hangs") from None
        errors = p.stderr.read().decode(errors="replace")
    with open(log, encoding="utf-8", errors="replace") as f:
        calls = [m for m in (re.match(r"\d+ +(\w+)\((.*)", line) for line in f) if m]
    os.unlink(log)
    return said, p.returncode, [(m[1], m[2]) for m in calls], errors


def files(root):
    """{path from `root`: contents} of its regular files."""
    found = {}
    for folder, _, names in os.walk(root):
        for name in names:
            path = os.path.join(folder, name)
            if os.path.isfile(path) and not os.path.islink(path):
                found[os.path.relpath(path, root)] = read(path)
    return found


def in_trash(root):
    return {k.removeprefix("data/Trash/files/"): v for k, v in files(root).items()
            if k.startswith("data/Trash/files/")}


def judge(root, operation, before, said, status, what):
    name, _, _, stays, _, _ = operation
    call, killed = what
    after = files(root)
    trashed = in_trash(root)
    old = {k.removeprefix("dst/"): v for k, v in before.items() if k.startswith("dst/")}
    new = {k.removeprefix("src/"): v for k, v in before.items() if k.startswith("src/")}
    complete = True
    for path, text in new.items():
        here, there = after.get("src/" + path), after.get("dst/" + path)
        if name == "delete":
            check(here in (text, None) or path == "f" and here == text, path, "is damaged")
            check(path != "f" or here == text, "deleted what it wasn't asked to")
            complete = complete and (here is None or path == "f")
            continue
        if name == "trash":
            there = trashed.get(path)
        if stays:
            check(here == text, "the original of", path, "is damaged")
        else:
            check(text in (here, there), path, "is lost")
        expected = {text, old.get(path)} | ({None} if path not in old else set())
        check(there in expected, path, "is half there:", repr(there)[:40])
        wanted = name != "upload" or path == "f"
        complete = complete and (there == text or not wanted) and (stays or here is None)
    for path in old:
        check(after.get("dst/" + path) is not None, path, "was replaced by nothing")
    if killed:
        return
    told = status != 0 or any(line.startswith((b"error?", b"untrashable?", b"failed")) for line in said)
    check(told or complete, "it failed without a word")
    check(told or call not in {"fsync", "syncfs", "write", "copy_file_range"}, "a failed", call, "wasn't told")
    left = [p for p in after if ".gbk-tmp-" in p]
    check(not left or call.startswith("unlink") or status != 0, "left behind:", left)


def examine(operation, calls):
    """What the calls of an undisturbed run show."""
    name, _, _, _, replaces, far = operation
    renames = [(c, a) for c, a in calls if c.startswith("rename")]
    if not replaces and name != "trash":        # there, the C version's are GLib's own
        check(all("RENAME_NOREPLACE" in a for c, a in renames), "a new name could replace something:", renames)
    if name in ("copy", "copy-over", "move", "move-over", "trash", "upload"):
        check(renames, "no rename at all")
    for call, args in calls:
        if call == "openat" and not args.startswith("AT_FDCWD") and "O_DIRECTORY" in args:
            check("O_NOFOLLOW" in args, "a folder opened through a link:", args)
    if name in ("copy-over", "upload", "move-far-over"):
        durable = False
        for call, args in calls:
            if call in ("write", "copy_file_range") and not args.startswith("1,"):
                durable = False
            elif call in ("fsync", "syncfs"):
                durable = True
            elif call.startswith("rename") and "NOREPLACE" not in args:
                check(durable, "replaced before the new contents were on the disk:", args)
                durable = False
    if far:
        gone = [i for i, (c, a) in enumerate(calls) if c.startswith("unlink") and ".gbk-tmp-" not in a]
        safe = [i for i, (c, _) in enumerate(calls) if c == "syncfs"]
        check(safe and gone and safe[0] < gone[0], "deleted before the copy was on the disk")


def attempt(number, operation, call, nth, killed):
    root = os.path.join(SESSION, str(number))
    os.mkdir(root)
    try:
        _, build, args, *_ = operation
        build(root)
        before = files(root)
        how = "signal=KILL" if killed else "error=EIO"
        said, status, _, errors = run(root, args, ("-e", f"inject={call}:{how}:when={nth}"))
        try:
            check(killed or status in (0, 2), "it ended with", status, errors[-800:])
            judge(root, operation, before, said, status, (call, killed))
        except Wrong as why:
            how = "killed at" if killed else "failing"
            return f"{how} {call} number {nth}: {why}"
        return None
    finally:
        shutil.rmtree(root)


def faults(operation, first):
    """Run it undisturbed, then with everything going wrong in turn. What it did wrong."""
    root = os.path.join(SESSION, "plain")
    os.mkdir(root)
    operation[1](root)
    before = files(root)
    said, status, calls, errors = run(root, operation[2])
    check(status == 0 and said and said[-1] == b"ok\n", "undisturbed, it failed:", said[-3:], errors[-800:])
    judge(root, operation, before, said, status, ("", False))
    shutil.rmtree(root)
    examine(operation, calls)
    # Not what happens before it has its arguments: loading the program.
    start = next(i for i, (_, args) in enumerate(calls) if root in args)
    counts, places = {}, []
    for i, (call, _) in enumerate(calls):
        counts[call] = counts.get(call, 0) + 1
        if i >= start:
            places.append((call, counts[call]))
    jobs = [(call, nth, killed) for call, nth in places for killed in (False, True)]
    with concurrent.futures.ThreadPoolExecutor(WORKERS) as pool:
        results = pool.map(lambda job: attempt(first + job[0], operation, *job[1]), enumerate(jobs))
        return len(jobs), [r for r in results if r]


def main():
    check(os.geteuid() != 0, "run as root")
    os.umask(0o022)
    only = sys.argv[1:]
    failed = 0
    number = 1000
    print(f"1..{len(OPERATIONS)}")
    for i, operation in enumerate(OPERATIONS, 1):
        name = operation[0]
        if only and name not in only:
            print(f"ok {i} {name} # SKIP")
            continue
        try:
            runs, wrong = faults(operation, number)
            number += runs
        except Wrong as why:
            runs, wrong = 1, [str(why)]
        print(f"{'not ok' if wrong else 'ok'} {i} {name}", flush=True)
        print(f"# {runs} faults", flush=True)
        for text in wrong[:20]:
            print("# " + text.replace("\n", "\n# "), flush=True)
        failed += bool(wrong)
    return 1 if failed else 0


try:
    sys.exit(main())
finally:
    shutil.rmtree(SESSION, ignore_errors=True)
