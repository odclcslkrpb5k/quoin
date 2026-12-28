#!/usr/bin/env python3
"""The wire protocol, judged from outside. $PROTO_DRIVER reads inputs and says what it understood
(crates/fs-driver/src/bin/proto-driver.rs). Two judges:

- tests/golden/proto.txt: inputs with the C version's answers. It outlives the C.
- $PROTO_REFEREE, if set: the other version, on SECONDS_EACH seconds of new random inputs.

The inputs are messages of every kind, written here from the format's description, and then often
damaged: a byte changed, bytes taken out or put in, the length wrong or put right again.

`proto.py --write` writes the golden file (from $PROTO_DRIVER), `proto.py --seeds DIR` one file of
each kind for the fuzzers."""
import os
import random
import struct
import subprocess
import sys
import time

GOLDEN = os.environ.get("GOLDEN") or os.path.join(os.path.dirname(os.path.abspath(__file__)), "../golden/proto.txt")

NAMES = [b"a", b"c.txt", b"new\nline", b"with space", "ü".encode(), b"\xff", b".hidden", b"x" * 255]
BAD_NAMES = [b"", b".", b"..", b"a/b", b"nul\0", b"y" * 256]
PATHS = [b"/", b"/a", b"/home/me/some folder", "/ü".encode(), b"/\xff\xfe", b"/" + b"p" * 4094]
BAD_PATHS = [b"", b"relative", b"/nul\0", b"/" + b"p" * 4095]
TEXTS = [b"", b"main", "main ↑1 · 3 modified".encode(), b"broken \xe2\x82 text \xff\xff", b"t" * 1024,
         "€".encode() * 341, b"\xff" * 1024]
KINDS = {"hello": 1, "scan": 2, "info": 3, "failed": 4, "pong": 5, "listing": 6, "stated": 7, "data": 8,
         "end": 9, "removed": 10, "question": 11, "progress": 12, "created": 13, "done": 14,
         "resolved": 15, "uploaded": 16, "git": 17, "watch": 64, "unwatch": 65, "get_info": 66,
         "ping": 67, "list": 68, "lstat": 69, "read": 70, "credit": 71, "cancel": 72, "remove": 73,
         "session": 74, "forget": 75, "sources": 76, "job": 77, "answer": 78, "resolve": 79}


class Writer:
    """Random messages. `odd`: how often something is put where it isn't allowed."""

    def __init__(self, rng, odd):
        self.rng, self.odd = rng, odd

    def is_odd(self):
        return self.rng.random() < self.odd

    def one(self, good, bad):
        return self.rng.choice(bad if self.is_odd() else good)

    def u8(self, limit):
        return bytes([self.rng.randrange(256) if self.is_odd() else self.rng.randrange(limit)])

    def u32(self, *some):
        return struct.pack("<I", self.rng.choice(some or (0, 1, 1000, 2**32 - 1)))

    def u64(self):
        return struct.pack("<Q", self.rng.choice((0, 1, 4096, 2**63 - 1, self.rng.getrandbits(48))))

    def i64(self):
        return struct.pack("<q", self.rng.choice((0, 1, -1, 2**63 - 1, -(2**63), 1_700_000_000 * 10**9)))

    def string(self, s):
        return struct.pack("<H", len(s)) + s

    def name(self):
        return self.string(self.one(NAMES, BAD_NAMES))

    def path(self):
        return self.string(self.one(PATHS, BAD_PATHS))

    def text(self):
        return self.string(self.one(TEXTS, [b"u" * 1025, b"n\0l"]))

    def user(self):
        return self.string(self.one([b"root", b"", b"\xff" * 255], [b"u" * 256, b"n\0l"]))

    def token(self):
        return b"".join(self.u64() for _ in range(4)) + self.i64() + self.i64()

    def many(self, one, least=0):
        n = self.rng.choice((least, 1, 2, 5))
        items = [one() for _ in range(n)]
        return struct.pack("<I", n + (self.rng.choice((-1, 1)) if n and self.is_odd() else 0)) + b"".join(items)

    def distinct(self, one):
        names = self.rng.sample(NAMES, self.rng.randrange(5))
        if names and self.is_odd():
            names.append(names[0])
        return struct.pack("<I", len(names)) + b"".join(one(n) for n in names)

    def error(self):
        return self.u32(0, 1, 14, 47, 48, 99, *([100, 2**31] if self.is_odd() else [])) + self.text()

    def details(self, name):
        link = self.rng.random() < 0.3
        mode = 0o120777 if link else self.rng.choice((0o100644, 0o040755, 0o020600, 0o060600, 0o010600, 0o140700))
        if self.is_odd():
            mode = self.rng.choice((0, 0o120777, 0o100644, 0o170000))
        size = struct.pack("<Q", 2**63 if self.is_odd() else self.rng.getrandbits(40))
        return (self.string(name) + struct.pack("<I", mode) + self.u32() + self.u32() + self.u64() + size
                + self.u64() * 3 + self.i64() * 3 + self.string(self.rng.choice(PATHS) if link else b""))

    def entry(self):
        return self.name() + self.u8(7) + self.u8(8) + self.u64() + self.i64()

    def hello(self):
        build = self.one([b"dev", b"f2e34f106d6e", b"b" * 64], [b"", b"UPPER", b"c" * 65])
        machine = self.one([b"", b"0123456789abcdefABCDEF"], [b"xyz", b"0" * 65])
        return self.u32() + self.string(build) + self.string(machine) + self.u32() + self.path()

    def scan(self):
        kind = self.rng.randrange(4)
        flags = self.u8(16)
        head = flags + self.u64()
        if kind == 0:
            body = self.u32(0) + (self.many(self.name) if self.is_odd() else self.u32(0)) + self.many(self.entry)
        elif kind == 1:
            body = self.u32(0) + self.many(self.name) + self.many(self.entry)
        else:
            errno = (1, 13, 4095) if kind == 2 else (0,)
            body = self.u32(*((0, 1, 4096) if self.is_odd() else errno)) + self.u32(0) + (
                self.many(self.entry) if self.is_odd() else self.u32(0))
        return bytes([kind if not self.is_odd() else 4]) + head + body

    def git_file(self):
        if self.rng.random() < 0.3:
            return bytes([3 if self.is_odd() else 1]) + self.text()
        commit = self.rng.random() < 0.6
        body = bytes([2 if commit else 0]) + self.u8(7) + self.text()
        if commit:
            when = struct.pack("<q", self.one((0, 1_700_000_000, 253402300799), (-1, 253402300800)))
            body += self.text() + self.text() + when + self.text()
        return body

    def info(self):
        flags = self.rng.getrandbits(5)
        if flags & 1:
            flags |= 32
        if self.is_odd():
            flags ^= self.rng.choice((1, 32, 128))
        git = self.rng.random() < 0.5
        flags |= 64 if git else 0
        body = bytes([flags]) + self.u32() + self.u64() + self.u32() + self.u32()
        body += b"".join(self.i64() for _ in range(4))
        body += self.user() if flags & 8 else b""
        body += self.user() if flags & 16 else b""
        body += self.string(self.rng.choice((b"", b"target", b"../\xff"))) if flags & 32 else b""
        return body + (self.git_file() if git else b"")

    def git(self):
        if self.rng.random() < 0.2:
            return self.one((bytes(6),), (bytes([32]) + bytes(5), bytes([0, 1, 0, 0, 0, 0])))
        flags = 4 | self.rng.choice((0, 1)) | self.rng.choice((0, 8)) | self.rng.choice((0, 16)) | self.rng.choice((0, 32))
        if self.is_odd():
            flags ^= self.rng.choice((2, 4, 64, 128))
        texts = sum((flags >> bit) & 1 for bit in (0, 3, 4))
        state = lambda: bytes([self.one(range(1, 7), (0, 7))])
        return bytes([flags]) + self.u8(7) + b"".join(self.text() for _ in range(texts)) + self.distinct(
            lambda n: self.string(n) + state())

    def question(self):
        kind = self.rng.randrange(4)
        flag = self.u8(2 if kind in (0, 3) or self.is_odd() else 1)
        return bytes([4 if self.is_odd() else kind]) + flag + self.path() + (
            self.path() if kind == 0 else self.error() if kind == 1 else b"")

    def job(self):
        kind = self.rng.randrange(12)
        odd = self.is_odd
        here = kind in (0, 1, 4) and self.rng.random() < 0.5
        to = kind in (0, 1, 4, 6, 7, 11)
        named = kind in (5, 6, 7)
        rwx = self.rng.choice((0, 0o755, 0o777)) if kind == 10 else 0
        words = [b"ls", b"-l", b"\xff"][:self.rng.randrange(1, 4)] if kind == 11 else []
        if odd():
            here, to = not here, to != odd()
        if odd():
            named, rwx = not named, self.rng.choice((1, 0o1000))
        if odd():
            words = [b"", b"x"] if words else [b"x"]
        return (bytes([12 if odd() else kind, here]) + self.u64() + (self.path() if to else self.string(b""))
                + self.token() + (self.name() if named else self.string(b"")) + struct.pack("<I", rwx)
                + struct.pack("<H", len(words)) + b"".join(self.string(w) for w in words))

    def payload(self, kind):
        nothing = lambda: b""
        request = lambda: self.u64() + self.path()
        return {
            "hello": self.hello, "scan": self.scan, "info": self.info, "failed": self.error,
            "listing": lambda: self.u8(2) + self.distinct(self.details),
            "stated": lambda: self.details(b"x" if self.is_odd() else b""),
            "data": lambda: self.rng.randbytes(self.one((0, 1, 100), (65536, 65537))),
            "end": lambda: self.u8(2) + self.token(), "question": self.question,
            "progress": lambda: self.u64() + self.u64() + self.string(self.one((b"", b"a", b"/x"), (b"n\0",))),
            "created": lambda: self.many(self.name, 0 if self.is_odd() else 1),
            "resolved": self.path, "uploaded": self.token, "git": self.git, "watch": self.path,
            "get_info": self.path, "resolve": self.path, "list": request, "lstat": request,
            "remove": request, "read": lambda: request() + self.u32(), "credit": self.u32,
            "session": lambda: self.u8(2),
            "sources": lambda: self.many(self.path, 0 if self.is_odd() else 1), "job": self.job,
            "answer": lambda: self.u8(4) + self.u8(2),
        }.get(kind, nothing)()

    def frame(self, kind):
        channel = 0 if kind == "hello" and not self.is_odd() else self.rng.choice((0, 1, 2**63, 2**64 - 1))
        body = bytes([KINDS[kind]]) + struct.pack("<Q", channel) + self.payload(kind)
        return struct.pack("<I", len(body)) + body

    def damaged(self, data):
        """With a few bytes wrong. Mostly its length is right, or nothing after it would be read."""
        data = bytearray(data)
        for _ in range(self.rng.choice((1, 1, 2, 4))):
            if len(data) <= 4:
                break
            at = self.rng.randrange(4, len(data))
            what = self.rng.randrange(4)
            if what == 0:
                data[at] = self.rng.randrange(256)
            elif what == 1:
                data[at] ^= 1 << self.rng.randrange(8)
            elif what == 2:
                del data[at:at + self.rng.choice((1, 2, 8))]
            else:
                data[at:at] = self.rng.choice((b"\0", b"\xff", bytes(8), b"/"))
        if self.rng.random() < 0.9:
            data[:4] = struct.pack("<I", max(len(data) - 4, 0))
        return bytes(data)


def each_place(names, paths):
    """Frames with each name and each path in every place for one, and otherwise right."""
    return [f"frames {(struct.pack('<I', len(p) + 9) + bytes([KINDS[k]]) + bytes(8) + p).hex()}"
            for k, p in places(names, paths)]


def places(names, paths):
    w = Writer(random.Random(2), 0)
    n, u32 = struct.pack("<I", 1), lambda x: struct.pack("<I", x)
    token, times = bytes(48), bytes(24)
    details = u32(0o100644) + bytes(48)
    for name in names:
        s = w.string(name)
        yield "created", n + s
        yield "git", bytes([4, 0]) + n + s + b"\1"
        yield "scan", bytes([1, 0]) + bytes(12) + n + s + bytes(4)
        yield "scan", bytes([0, 0]) + bytes(12) + bytes(4) + n + s + bytes(18)
        yield "listing", b"\1" + n + s + details + times + bytes(2)
        for kind in (6, 7):
            yield "job", bytes([kind, 0]) + bytes(8) + w.string(b"/") + token + s + bytes(6)
        yield "job", bytes([5, 0]) + bytes(8) + bytes(2) + token + s + bytes(6)
    for path in paths:
        s = w.string(path)
        for kind in ("watch", "get_info", "resolve", "resolved"):
            yield kind, s
        for kind in ("list", "lstat", "remove"):
            yield kind, bytes(8) + s
        yield "read", bytes(8) + s + bytes(4)
        yield "sources", n + s
        yield "question", bytes([2, 0]) + s
        yield "question", bytes([0, 0]) + w.string(b"/") + s
        yield "hello", u32(4) + w.string(b"dev") + bytes(2) + u32(1) + s
        for kind in (0, 1, 4):
            yield "job", bytes([kind, 0]) + bytes(8) + s + token + bytes(8)


def greeting(rng):
    line = rng.choice((b"QUOIN-SERVE 4 dev\n", b"QUOIN-SERVE 999999999 f2e34f106d6e-dirty\nrest",
                       b"QUOIN-SERVE 1000000000 dev\n", b"QUOIN-SERVE  dev\n", b"QUOIN-SERVE 4 \n",
                       b"QUOIN-SERVE 4 De\n", b"QUOIN-SERVE 4\n", b"QUOIN-SERVE 4 dev", b"Welcome!\n", b"", b"\n",
                       b"QUOIN-SERVE 4 " + b"b" * 64 + b"\n", b"QUOIN-SERVE 4 " + b"b" * 65 + b"\n",
                       b"z" * 255, b"z" * 256, b"z" * 255 + b"\n", b"z" * 256 + b"\n", b"QUOIN-SERVE +4 dev\n"))
    if rng.random() < 0.3 and line:
        line = line[:rng.randrange(len(line))] + rng.choice((b"", b" ", b"\n", b"\xff"))
    return "greeting " + line.hex()


def inputs(rng):
    if rng.random() < 0.05:
        return greeting(rng)
    w = Writer(rng, rng.choice((0, 0, 0.03, 0.1)))
    parts = [w.frame(rng.choice(list(KINDS))) for _ in range(rng.choice((1, 1, 1, 3)))]
    if rng.random() < 0.4:
        parts[-1] = w.damaged(parts[-1])
    data = b"".join(parts)
    if rng.random() < 0.05:
        data = data[:rng.randrange(len(data))]
    return "frames " + data.hex()


def answers(program, lines):
    p = subprocess.run([program], input="\n".join(lines) + "\n", capture_output=True, text=True, check=False)
    if p.returncode != 0:
        raise SystemExit(f"Bail out! {program} ended with {p.returncode}: {p.stderr[-2000:]}")
    return p.stdout.splitlines()


def differences(lines, wanted, got):
    if len(wanted) != len(got):
        return [f"{len(got)} answers, not {len(wanted)}"]
    return [f"{l[:3000]}\n#   {w[:3000]}\n#   {g[:3000]}" for l, w, g in zip(lines, wanted, got) if w != g]


def tell(number, name, bad, note):
    print(f"{'not ok' if bad else 'ok'} {number} {name}\n# {note}")
    for difference in bad[:5]:
        print("# " + difference)


def main():
    driver = os.environ.get("PROTO_DRIVER")
    if sys.argv[1:2] == ["--seeds"]:
        for kind in KINDS:
            with open(f"{sys.argv[2]}/{kind}", "wb") as f:
                w = Writer(random.Random(1), 0)
                f.write(b"".join(w.frame(kind) for _ in range(12)))
        return 0
    if sys.argv[1:] == ["--write"]:
        rng = random.Random(4)
        lines = [f"frames {Writer(rng, 0).frame(kind).hex()}" for kind in KINDS for _ in range(12)]
        lines += [greeting(rng) for _ in range(60)] + [inputs(rng) for _ in range(1200)]
        good, refused = each_place([b"a"], [b"/a"]), each_place(BAD_NAMES, BAD_PATHS)
        lines = [l for l in dict.fromkeys(lines + good + refused) if len(l) < 700]
        # Or they might be refused for something else.
        assert not any("refused" in a for a in answers(driver, good))
        assert all(a == "refused end" for a in answers(driver, refused))
        with open(GOLDEN, "w", encoding="ascii") as f:
            f.writelines(f"{l}\n{a}\n" for l, a in zip(lines, answers(driver, lines)))
        return 0

    referee = os.environ.get("PROTO_REFEREE")
    print(f"1..{2 if referee else 1}")
    with open(GOLDEN, encoding="ascii") as f:
        golden = f.read().splitlines()
    bad = differences(golden[::2], golden[1::2], answers(driver, golden[::2]))
    tell(1, "golden", bad, f"{len(golden) // 2} inputs")
    if referee:
        seed = int(os.environ.get("SEED", time.time_ns()))
        rng, count, understood, more = random.Random(seed), 0, 0, []
        end = time.monotonic() + float(os.environ.get("SECONDS_EACH", "15"))
        while time.monotonic() < end and not more:
            lines = [inputs(rng) for _ in range(5000)]
            wanted = answers(referee, lines)
            more = differences(lines, wanted, answers(driver, lines))
            count += len(lines)
            understood += sum(not w.startswith(("refused", "malformed", "partial")) for w in wanted)
        tell(2, "the-same", more, f"SEED={seed}: {count} inputs, {understood} of them understood")
        bad += more
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
