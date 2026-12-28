#!/usr/bin/env python3
"""What Quoin decides without asking the system, judged from outside: $LOGIC_DRIVER answers questions
(crates/fs-driver/src/bin/logic-driver.rs says which). Two judges, as for the protocol (proto.py):

- tests/golden/logic.txt: questions with the C version's answers. It outlives the C.
- $LOGIC_REFEREE, if set: the other version, on SECONDS_EACH seconds of new random questions, and on
  every letter there is.

`logic.py --write` writes the golden file (from $LOGIC_DRIVER)."""
import os
import random
import re
import sys
import time

from proto import answers, differences, tell

GOLDEN = os.environ.get("GOLDEN") or os.path.join(os.path.dirname(os.path.abspath(__file__)), "../golden/logic.txt")

LETTERS = ["a", "b", "A", "B", "Z", "é", "e\u0301", "É", "ß", "ẞ", "SS", "ς", "Σ", "σ", "ж", "Ж", "日本", "한글", "ﬁ", "İ"]
NAME_PARTS = LETTERS + ["0", "00", "1", "01", "2", "9", "10", "010", "99999999999999999999999", "-", "_", ".", " ", ":",
                        "~", "(", "file", "v1.9", "v1.10"]
PATHS = ["/", "/a", "/a/b", "/a/bc", "/a/b/c d", "/a//b/./c/../d/", "/..", "/../x", "/a/../..", "/tmp/caf\udce9", "/ü",
         "/a/.b", "/a/...", "/a%20b", "/a#b", "/a?b", "/a;b", "/a&b=c+d,e$f!g~h*i'j(k)l:m@n", "/new\nline", "/a\tb",
         "/[x]", "/\"q\"", "/a\\b", "///"]
HOSTS = ["", "ws:", "me@ws.local:", "[::1]:", "10.0.0.1:", "a%b:", "-oProxyCommand=x:", "a b:", "ws;id:", ":", "[::1:", "[]x:",
         "x" * 255 + ":", "x" * 256 + ":", "é:"]
WORDS = ["tool", "xterm", "'a b'", '"a b"', "a\\ b", "''", '""', "%d", "%f", "%F", "%c", "%%", "%", "%x", "--in=%d", "x%F",
         "%c%c", "$(x)", "a;b", "|", "#no", "a#b", "\\#", "'", '"', "\\", "\\\n", '"\\$ \\n \\" \\\\"', "'\\'", "é", "%é", '"%f"',
         "a'b'\"c\"d", "\\'", "%d/%f/%%", '"a\nb"', "#c\nd", '"\\']
TARGETS = ["image/png", "IMAGE/PNG", "image/jpeg", "image/x-odd", "image/", "audio/ogg", "video/mp4", "application/pdf",
           "text/plain", "text/plain;charset=utf-8", "UTF8_STRING", "STRING", "TEXT", "TARGETS", "text/html", "imag"]
TYPES = TARGETS + ["image/webp", "image/x-icon", "audio/x-wav", "audio/WAV", "font/ttf", "application/zip", "x"]


def pack(text):
    return text if isinstance(text, bytes) else text.encode("utf-8", "surrogateescape")


def ask(what, *args):
    return " ".join([what, *(pack(a).hex() for a in args)])


class Questions:
    def __init__(self, rng):
        self.rng = rng

    def some(self, parts, most):
        return "".join(self.rng.choice(parts) for _ in range(self.rng.randrange(most + 1)))

    def name(self):
        return self.some(NAME_PARTS, 5)

    def place(self):
        return self.rng.choice(HOSTS[:5] if self.rng.random() < 0.9 else HOSTS) + self.rng.choice(PATHS)

    def damaged(self, text, by=b"%/:#\n\t .~[]@\xff\x7fA0\x01"):
        """Mostly as it is; sometimes with a few bytes changed. None is a NUL, where a C string would end."""
        text = bytearray(pack(text))
        if text and self.rng.random() < 0.3:
            for _ in range(self.rng.choice((1, 2))):
                text[self.rng.randrange(len(text))] = self.rng.choice(by)
        return bytes(text)

    def uri(self):
        scheme = self.rng.choice(("file://", "file://", "file:", "FILE://", "http://", "", "file:/"))
        host = self.rng.choice(("", "", "", "localhost", "LOCALHOST", "other", "other.org"))
        return scheme + host + self.rng.choice(("/tmp/a", "/", "/a%20b", "/a%2Fb", "/a%00b", "/%C3%A9", "/a%2", "/a%zz", "/a#b",
                                                "/a?b=c", "rel", "/a//b/../c", "/caf\udce9", "/%ff", ""))

    def clip(self):
        first = self.rng.choice(("copy", "cut", "cut\r", " cut", "#cut", "", "move"))
        end = self.rng.choice(("\n", "\r\n", "\n \n"))
        return end.join([first] + [self.uri() for _ in range(self.rng.randrange(4))]) + self.rng.choice(("", end))

    def places(self):
        host = lambda: self.rng.choice(("", "ws", "me%40ws", "%2DoX", "-oX", "a%20b", "%", "a%00"))
        path = lambda: self.rng.choice(("/", "/a%20b", "/a/../b", "rel", "", "/a%00", "/%ff", "/a\tb", "/a%2", "%2Fa"))
        lines = [host() + self.rng.choice(("\t", "\t", "\t", " ")) + path() for _ in range(self.rng.randrange(4))]
        return "\n".join([self.rng.choice(("copy", "cut", "copy", "cut ", ""))] + lines)

    def web(self):
        scheme = self.rng.choice(("http://", "https://", "HTTPS://", "ftp://", "http:/", "http:", ""))
        host = self.rng.choice(("a.org", "a.org:80", "a.org:x", "a.org:99999", "me@a.org", "[::1]", "[::1]:8", "", ":80", "a_b",
                                "a.org:"))
        path = self.rng.choice(("", "/", "/a.png", "/x/a%20b.zip", "/a/", "/a%2Fb", "/a%00", "/..", "/.", "/%ff", "/é", "/a%0Ab",
                                "/a//", "/" + "n" * 200, "/" + "n" * 201))
        return scheme + host + path + self.rng.choice(("", "", "?q=/x/y", "#f/g", "?a#b"))

    def globs(self):
        line = lambda: ":".join((self.rng.choice(("50", "50", "60", "1000", "1001", "0", "-1", "+5", "", " 50", "050")),
                                 self.rng.choice(("a/gz", "a/tar", "text/c", "text/c++", "bad", "a/b/c", "/x", "é/x", "font/f")),
                                 self.rng.choice(("*.gz", "*.tar.gz", "*.c", "*.C", "*.*", "*.", "x.c", "*.Gz", "*.a b", "*.é", "*.x" * 1,
                                                  "*." + "y" * 64, "*." + "y" * 65)))) + self.rng.choice(
                                                      ("", "", "", ":cs", ":x,cs", ":CS", ":cs:x", ":"))
        return "\n".join(["# a comment"] * self.rng.randrange(2) + [line() for _ in range(self.rng.randrange(7))])

    def icons(self):
        line = lambda: self.rng.choice(("a/gz", "a/tar", "text/c", "bad", "font/f", "inode/directory")) + self.rng.choice((":", ":", "")) \
            + self.rng.choice(("package-x-generic", "text-x-script", "", "a/b", "a:b", "i" * 255, "i" * 256))
        return "\n".join(line() for _ in range(self.rng.randrange(4)))

    def value(self, *some):
        """Mostly one of these. Sometimes with an escape, odd blanks, or something else."""
        text = self.rng.choice(some)
        if self.rng.random() < 0.08:
            at = self.rng.randrange(len(text) + 1)
            text = text[:at] + self.rng.choice(("\\s", "\\t", "\\n", "\\x", "\\\\", "\\", "\\;", ";", "%", "'", " ", "é", "/", "*")) + text[at:]
        return self.rng.choice(("", "", "", " ")) + text + self.rng.choice(("", "", "", "", " ", "\r"))

    def section(self):
        v, rng = self.value, self.rng
        kind = rng.randrange(8)
        if kind <= 2:
            keys = {"Terminal": ("st -d %d", "st", "st %f", ""), "TerminalRun": ("st -e %c", "st -d %d %c", "st"),
                    "ShowHidden": ("true", "false", "yes"), "FullPathInTitle": ("true", "false", "True"),
                    "SortBy": ("name", "modified", "size", "Size"), "IconSize": ("16", "96", "256", "15", "257", "+48", "048", "x"),
                    "IconFolders": ("~/Applications;/opt/a/;~", "/a/../b", "~//x", "rel", "~u", ";", "", "/a;;/b"),
                    "Nothing": ("x",)}
            head, good = "[General]", 7
        elif kind == 3:
            keys = {"sh": ("sh", "bash -e", "st %f", ""), "PY": ("python3 -u",), "b.c": ("x",), "c": ("'c c' d", "''"), ".x": ("y",), "é": ("y",)}
            head, good = "[Interpreters]", 4
        elif kind == 4:
            keys = {"sh": ("a/b", "text/x-sh"), "b.c": ("c/d",), "C": ("text/c++", "e/f"), "z.": ("a/b",), "a b": ("a/b",)}
            head, good = "[Types]", 3
        else:
            keys = {"Name": ("View", "Größer…", "View", ""), "Command": ("v %f", "v %F", "v %d", "v %f", "v %c"),
                    "Types": ("image/*", "*", "image/png;text/plain;", "text/plain", "*/png", "image", "a/b/c", ";"),
                    "Directories": ("true", "false"), "RemoteCommand": ("r %f", "r"), "Icon": ("x",)}
            head, good = f"[Action {rng.choice(('a', 'b', 'c d', 'a', ''))}]", 5
        names = list(keys)[:good if rng.random() < 0.95 else None]
        chosen = names[:3] if kind > 4 else []
        chosen = [n for n in names if rng.random() < 0.95 and (n in chosen or rng.random() < 0.4)]
        sane = rng.random() < 0.8
        lines = [n + rng.choice(("=", "=", "=", " = ")) + (v(*keys[n][:2]) if sane else v(*keys[n])) for n in chosen]
        return "\n".join([rng.choice((head, head, head, head + " "))] + lines)

    def config(self):
        parts = [self.section() for _ in range(self.rng.randrange(1, 4))]
        if self.rng.random() < 0.15:
            parts.insert(self.rng.randrange(len(parts) + 1), self.rng.choice(
                ("# a comment", "", "[Bogus]", "[]", "[a", "nothing", "=x", "a=b", "[General] x", "[a[b]", "x[=y", "[General", "a b=c")))
        # Left out, as only C minds or refuses them: a blank before a [Group], a last line that ends with
        # \\r alone, and a key for another language.
        text = "\n".join(parts)
        return text + ("\n" if text.endswith("\r") else self.rng.choice(("", "\n")))

    def menu(self):
        rng = self.rng
        actions = "[Action a]\nName=A\nTypes=image/*\nCommand=x %F\nRemoteCommand=y %f\n[Action b]\nName=B\nTypes=*\nDirectories=true\nCommand=x"
        on = rng.choice(("items", "items", "items", "background", "path-bar"))
        host = rng.choice(("", "", "ws:"))
        items = []
        for _ in range(1 if on != "items" else rng.randrange(1, 4)):
            kind = "d" if on != "items" else rng.choice(("d", "f", "f", "fx", "fs", "fxs", "o", "os"))
            items += [kind, host + "/d/x", "inode/directory" if kind == "d" else rng.choice(("image/png", "text/plain"))]
        return ask("menu", rng.choice((actions, actions, "")), on, *items)

    def file(self):
        return self.rng.choice((".", "", "x", "x.", "x.y", "é")) + self.rng.choice(
            ("gz", ".gz", ".GZ", ".tar.gz", ".TAR.gz", ".c", ".C", ".x.c", "..c", ".é", ".gz.", "." + "y" * 64, "." + "y" * 65, ".x"))

    def one(self):
        rng, kind = self.rng, self.rng.randrange(24)
        names = [self.name(), self.name()]
        if kind == 0:
            return ask("key", names[0])
        if kind <= 3:
            start = names[0] if rng.random() < 0.7 else ""
            return ask("compare", start + names[1], start + self.name())
        if kind == 4:
            return ask("place", self.place())
        if kind == 5:
            return ask("join", self.place(), rng.choice(("..", "x", "../e", ".", "", "/etc", "a//b/", "../../..", "é")))
        if kind == 6:
            return ask("related", self.place(), self.place())
        if kind <= 8:
            text = rng.choice(HOSTS) + rng.choice(PATHS + ["", "~", "~/", "~/x", "~x", "rel", "./a:b", "d/a:b", "a:b:c"])
            return ask("address", self.damaged(text))
        if kind == 9:
            args = [rng.choice(PATHS + ["x", "./y/", "../z", "", "file:x"]) if rng.random() < 0.6 else self.uri()
                    for _ in range(rng.randrange(1, 5))]
            return ask("select", "/home/me", *args)
        if kind <= 12:
            template = rng.choice((" ", " ", "  ", "\t", "\n", "")).join(rng.choice(WORDS) for _ in range(rng.randrange(1, 5)))
            template = rng.choice(("tool ", "tool ", "tool ", "")) + template
            return ask("command", rng.choice(("dfF", "dfF", "d", "dc")), template, "/a dir", *["/x/-rf", "/x/$(y) z"][:rng.randrange(3)])
        if kind <= 14:
            return ask("type", self.globs(), self.icons(), self.file())
        if kind == 15:
            return ask(rng.choice(("gnome", "uris")), self.damaged(self.clip()))
        if kind == 16:
            return ask("places", self.damaged(self.places()))
        if kind == 17:
            return ask("say", *[rng.choice(PATHS) for _ in range(rng.randrange(1, 4))])
        if kind == 18:
            if rng.random() < 0.3:
                return ask("extension", rng.choice(TYPES))
            return ask("pick", *rng.sample(TARGETS, rng.randrange(1, 5)))
        if kind <= 21:
            return ask("config", self.config())
        if kind == 22:
            return self.menu()
        url = self.web()
        return ask("url-name", url) if rng.random() < 0.5 else ask("url", self.damaged(rng.choice(("", " ", "\n")) + url + rng.choice(("", "\r\n", " x")),
                                                                                           # Machines with odd brackets: refused here, not in C.
                                                                                           b"%/:#\n\t .~\xff\x7fA0\x01"))


def as_in_c(answer):
    """The Rust version shows a character that nobody would see by its number, on purpose; C shows it as it
    is. All else has to be the same."""
    def plain(sign):
        short = {"\t": r"\t", "\n": r"\n", "\r": r"\r"}
        letter = chr(int(sign[1], 16))
        return short.get(letter) or "".join(f"\\x{byte:02x}" for byte in letter.encode())
    return re.sub(r"<U\+([0-9A-F]{4,6})>", plain, answer)


def every_letter():
    """Not Cherokee's: Unicode folds its small letters to capitals, Rust's version the other way round.
    Which are equal is the same, and only how they sort against other scripts differs."""
    cherokee = (range(0x13A0, 0x13FE), range(0xAB70, 0xABC0))
    return [ask("key", "x" + chr(c)) for c in range(1, 0x110000)
            if not 0xD800 <= c < 0xE000 and not any(c in some for some in cherokee)]


def main():
    driver = os.environ["LOGIC_DRIVER"]
    if sys.argv[1:] == ["--write"]:
        questions = Questions(random.Random(5))
        lines = [ask("key", letter) for letter in LETTERS] + [questions.one() for _ in range(3500)]
        lines = [line for line in dict.fromkeys(lines) if len(line) < 500]
        with open(GOLDEN, "w", encoding="ascii") as f:
            f.writelines(f"{line}\n{a}\n" for line, a in zip(lines, answers(driver, lines)))
        return 0

    def ours(lines):
        return [as_in_c(answer) for answer in answers(driver, lines)]

    referee = os.environ.get("LOGIC_REFEREE")
    print(f"1..{3 if referee else 1}")
    with open(GOLDEN, encoding="ascii") as f:
        golden = f.read().splitlines()
    bad = differences(golden[::2], golden[1::2], ours(golden[::2]))
    tell(1, "golden", bad, f"{len(golden) // 2} questions")
    if referee:
        letters = every_letter()
        wrong = differences(letters, answers(referee, letters), ours(letters))
        tell(2, "every-letter", wrong, f"{len(letters)} letters, {len(wrong)} of them otherwise")
        seed = int(os.environ.get("SEED", time.time_ns()))
        questions, count, more = Questions(random.Random(seed)), 0, []
        end = time.monotonic() + float(os.environ.get("SECONDS_EACH", "15"))
        while time.monotonic() < end and not more:
            lines = [questions.one() for _ in range(5000)]
            more = differences(lines, answers(referee, lines), ours(lines))
            count += len(lines)
        tell(3, "the-same", more, f"SEED={seed}: {count} questions")
        bad += wrong + more
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
