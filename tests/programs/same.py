#!/usr/bin/env python3
"""The same operations by two drivers, $FILEOPS_DRIVER and $FILEOPS_REFEREE, on two copies of random
trees: what they ask, what they say and what is on the disk afterwards must be the same: names,
contents, permissions, owners, times, attributes and hard links. SECONDS_EACH (or 20) says how long;
SEED repeats one: a difference names its seed. FROM starts elsewhere than at 1. Prints TAP."""

import hashlib
import os
import random
import re
import shutil
import socket
import stat
import subprocess
import sys
import tempfile
import time

DRIVERS = [os.environ["FILEOPS_REFEREE"], os.environ["FILEOPS_DRIVER"]]
SECONDS = float(os.environ.get("SECONDS_EACH", "20"))
SESSION = tempfile.mkdtemp(prefix="quoin-same-")
NAMES = ["a", "b", "c.txt", "d.tar.gz", ".hidden", "with space", "new\nline", "ü", os.fsdecode(b"\xff"), "a (1)"]
START = time.time_ns() - 1_000_000_000      # the clock of files is a little behind


def grow(rng, root, folder, depth, made):
    """Puts random things in `folder`."""
    names = rng.sample(NAMES, rng.randint(1, 5))
    for name in names:
        path = os.path.join(folder, name)
        kind = rng.choices(["file", "folder", "link", "hard", "fifo", "socket"], [50, 25, 10, 10, 3, 2])[0]
        if kind == "folder" and depth < 3:
            os.mkdir(path)
            grow(rng, root, path, depth + 1, made)
            os.chmod(path, rng.choice([0o755, 0o755, 0o700, 0o2750, 0o1777, 0o555, 0o000]))
        elif kind == "link":
            os.symlink(rng.choice(["a", "nowhere", "..", "/etc/hostname"]), path)
        elif kind == "hard" and (reached := [m for m in made if os.path.lexists(m)]):
            os.link(rng.choice(reached), path)
            continue
        elif kind == "fifo":
            os.mkfifo(path, 0o640)
        elif kind == "socket" and len(os.fsencode(path)) < 100:
            socket.socket(socket.AF_UNIX).bind(path)
        else:
            with open(path, "wb") as f:
                f.write(rng.randbytes(rng.choice([0, 1, 100, 5000, 1 << 21])))
            if rng.random() < 0.2:
                os.setxattr(path, "user.gbk", rng.randbytes(rng.choice([0, 3, 100])))
            os.chmod(path, rng.choice([0o644, 0o644, 0o600, 0o4755, 0o444, 0o000]))
            made.append(path)
        when = rng.choice([1_000_000_000_123_456_789, -1_500_000_001, 1_700_000_000_000_000_000])
        os.utime(path, ns=(when, when + 7), follow_symlinks=False)


def answer(seed, root, fields):
    """By what is asked, not by when: folders may be read in another order."""
    word, *rest = fields
    asked = b"\t".join(f.replace(os.fsencode(root), b"") for f in rest[:2 if word == b"conflict?" else 1])
    dice = hashlib.sha256(b"%d" % seed + word + asked).digest()[0]
    if word == b"conflict?" or word == b"upload?":
        return ["replace", "replace", "skip", "both"][dice % 4]
    if word == b"error?":
        return "skip" if dice < 250 else "cancel"
    return ["delete", "keep"][dice % 2]


def unescape(text):
    def one(m):
        c = m[1]
        return bytes([int(c, 8)]) if c[:1].isdigit() else {
            b"n": b"\n", b"t": b"\t", b"r": b"\r", b"b": b"\b", b"f": b"\f", b"v": b"\v"}.get(c, c)
    return re.sub(rb"\\([0-7]{1,3}|.)", one, text)


def drive(driver, seed, root, args):
    env = {**os.environ, "HOME": SESSION, "XDG_DATA_HOME": root + "/data", "LC_ALL": "C.UTF-8"}
    said = []
    with subprocess.Popen([driver, *args], stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env) as p:
        for line in p.stdout:
            fields = [unescape(f) for f in line.rstrip(b"\n").split(b"\t")]
            if fields[0].endswith(b"?"):
                p.stdin.write(answer(seed, root, fields).encode() + b"\n")
                p.stdin.flush()
            # What it says of an error may differ, not that there is one, where, and of what kind.
            if fields[0] in (b"error?", b"failed"):
                fields = fields[:-1]
            said.append(tuple(f.replace(os.fsencode(root), b"") for f in fields))
    # The C version also names one that it failed to replace, as something of that name is there.
    failed = {os.path.basename(f[1]) for f in said if f[0] == b"error?"}
    return sorted(f for f in said if f[0] != b"created" or f[1] not in failed) + [p.returncode]


def picture(root):
    """Everything there is to know of what is in `root`."""
    found, links = {}, {}
    # Unreadable folders must be looked into as well: their permissions are noted first.
    waiting = [root]
    while waiting:
        folder = waiting.pop()
        for name in sorted(os.listdir(folder)):
            path = os.path.join(folder, name)
            rel = os.path.relpath(path, root)
            st = os.lstat(path)
            what = [stat.filemode(st.st_mode), st.st_uid, st.st_gid]
            # A time of now is a time of now.
            what.append(st.st_mtime_ns if st.st_mtime_ns < START else "now")
            if stat.S_ISDIR(st.st_mode):
                os.chmod(path, 0o700)
                waiting.append(path)
            elif stat.S_ISLNK(st.st_mode):
                what.append(os.readlink(path))
            elif stat.S_ISREG(st.st_mode):
                links.setdefault(st.st_ino, []).append(rel)
                os.chmod(path, 0o600)
                what.append([(a, os.getxattr(path, a)) for a in sorted(os.listxattr(path))])
                with open(path, "rb") as f:
                    text = f.read()
                if name.endswith(".trashinfo"):
                    what[0] = "a note"      # GLib lets everybody read it, in a folder nobody else may open
                    text = re.sub(rb"DeletionDate=.*", b"", text).replace(os.fsencode(root), b"")
                what.append(hashlib.sha256(text).hexdigest())
                os.chmod(path, stat.S_IMODE(st.st_mode))
            found[rel] = what
    return found, sorted(sorted(group) for group in links.values() if len(group) > 1)


def one(seed):
    """`None` if both did the same."""
    results = []
    for number, driver in enumerate(DRIVERS):
        rng = random.Random(seed)
        root = os.path.join(SESSION, "one two"[number * 4:][:3])
        os.makedirs(root + "/data")
        for top in ("src", "dst"):
            os.mkdir(f"{root}/{top}")
            grow(rng, root, f"{root}/{top}", 0, [])
        kind = rng.choice(["copy", "copy", "move", "move", "move", "trash", "delete"])
        paths = [os.path.join(root, "src", n) for n in sorted(os.listdir(root + "/src"))]
        paths = rng.sample(paths, rng.randint(1, len(paths)))
        args = [kind, *([root + "/dst"] if kind in ("copy", "move") else []), *paths]
        if kind == "move" and rng.random() < 0.6:
            args.insert(0, "--other-disk")
        said = drive(driver, seed, root, args)
        results.append((said, *picture(root)))
        shutil.rmtree(root)
    (said1, files1, links1), (said2, files2, links2) = results
    if results[0] == results[1]:
        return None
    lines = [f"seed {seed}: {[a.replace(SESSION, '') for a in args]!r}"]
    lines += [f"said only by the first: {s}" for s in said1 if s not in said2]
    lines += [f"said only by the second: {s}" for s in said2 if s not in said1]
    for path in sorted(files1.keys() | files2.keys()):
        if files1.get(path) != files2.get(path):
            lines.append(f"{path!r}: {files1.get(path)} against {files2.get(path)}")
    if links1 != links2:
        lines.append(f"hard links: {links1} against {links2}")
    return lines


def main():
    if os.geteuid() == 0:
        sys.exit("run as root, which hides what permissions do")
    os.umask(0o022)
    seed = int(os.environ.get("SEED", os.environ.get("FROM", "1")))
    end = time.monotonic() + SECONDS
    runs, wrong = 0, []
    while time.monotonic() < end and len(wrong) < 5 and (runs == 0 or "SEED" not in os.environ):
        difference = one(seed)
        runs += 1
        if difference:
            wrong.append(difference)
        seed += 1
    print("1..1")
    print(f"{'not ok' if wrong else 'ok'} 1 the-same")
    print(f"# {runs} random operations")
    for text in wrong:
        for line in text[:25]:
            print("# " + line[:400])
    return 1 if wrong else 0


try:
    sys.exit(main())
finally:
    subprocess.run(["chmod", "-R", "u+rwX", SESSION], check=False)
    shutil.rmtree(SESSION, ignore_errors=True)
