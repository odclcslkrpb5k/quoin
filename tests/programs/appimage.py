#!/usr/bin/env python3
"""quoin-appimage judged from outside: whatever $QUOIN_APPIMAGE is, in whatever language.

Only what the program prints, its exit status and its time count. Every AppImage is made here:
a copy of /bin/true marked as one, with an image by mksquashfs after it. Prints TAP.
"""

import concurrent.futures
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib

PROGRAM = os.environ["QUOIN_APPIMAGE"]
MAGIC = b"QUOIN-APPIMAGE 1\n"
ICON_MAX = 256
SECONDS = 20    # one run: the program gives itself 10 s of processor time
TOP = tempfile.mkdtemp(prefix="quoin-appimage-")
RED, CLEAR = (255, 0, 0, 255), (0, 0, 0, 0)


class Wrong(Exception):
    pass


def check(ok, *what):
    if not ok:
        raise Wrong(" ".join(str(w) for w in what))


def same(what, got, want):
    check(got == want, f"{what}: {got!r}, not {want!r}")


# ---- making AppImages ----

def png(width, height, pixel, kind=6, depth=8, extra=b"", noise=0):
    """A PNG whose raw samples for (x, y) are pixel(x, y); `noise` more bytes nobody can shrink."""
    def chunk(name, data):
        return struct.pack(">I", len(data)) + name + data + struct.pack(">I", zlib.crc32(name + data))
    rows = b"".join(b"\0" + b"".join(bytes(pixel(x, y)) for x in range(width)) for y in range(height))
    # A private chunk decoders must skip: it makes the file fill several blocks of the image.
    filler = chunk(b"quOn", os.urandom(noise)) if noise else b""
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, depth, kind, 0, 0, 0))
            + filler + extra + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))


def corner_icon(noise=0):
    """64 x 64: red, its left and top eighth transparent."""
    return png(64, 64, lambda x, y: RED if x >= 8 and y >= 8 else CLEAR, noise=noise)


DESKTOP = ("[Desktop Entry]\nType=Application\nName=Test App\nName[de]=Testprogramm\n"
           "X-AppImage-Version=1.2.3\nIcon=app\nExec=AppRun\n")
made = 0


def tree(files, links=()):
    """A folder holding `files` ({path: bytes or str}) and `links` ({path: target})."""
    global made
    made += 1
    folder = os.path.join(TOP, f"tree{made}")
    os.mkdir(folder)
    for path, data in files.items():
        full = os.path.join(folder, path)
        os.makedirs(os.path.dirname(full), exist_ok=True)
        with open(full, "wb") as f:
            f.write(data.encode() if isinstance(data, str) else data)
    for path, target in dict(links).items():
        os.symlink(target, os.path.join(folder, path))
    return folder


def image(folder, comp="gzip", *options):
    out = f"{folder}.{comp}.sqfs"
    subprocess.run(["mksquashfs", folder, out, "-comp", comp, "-noappend", "-quiet", "-all-root",
                    "-no-progress", "-processors", "1", *options],
                   check=True, stdout=subprocess.DEVNULL)
    with open(out, "rb") as f:
        return f.read()


def program_part(mark=b"AI\x02"):
    with open("/bin/true", "rb") as f:
        elf = bytearray(f.read())
    elf[8:11] = mark
    return bytes(elf)


def write(name, data):
    path = os.path.join(TOP, name)
    with open(path, "wb") as f:
        f.write(data)
    return path


def appimage(files, links=(), comp="gzip", *options):
    folder = tree(files, links)
    return write(os.path.basename(folder) + ".AppImage",
                 program_part() + image(folder, comp, *options))


# ---- running the program ----

def run(*args):
    try:
        return subprocess.run([PROGRAM, *args], stdin=subprocess.DEVNULL, capture_output=True,
                              timeout=SECONDS, check=False)
    except subprocess.TimeoutExpired as late:
        raise Wrong(f"{args}: still running after {SECONDS} s") from late


def parse(out):
    """(name, version, width, height, pixels as (a, r, g, b)): exactly the format, or Wrong."""
    check(out.startswith(MAGIC), "no magic:", out[:40])
    at = len(MAGIC)
    texts = []
    for _ in range(2):
        (length,) = struct.unpack_from("<I", out, at)
        check(length <= 1024 and at + 4 + length <= len(out), "a text's length:", length)
        text = out[at + 4:at + 4 + length].decode()     # an error here is a failure too
        check(all(ord(c) >= 0x20 for c in text), "a control character in", repr(text))
        texts.append(text)
        at += 4 + length
    width, height = struct.unpack_from("<II", out, at)
    at += 8
    check(width <= ICON_MAX and height <= ICON_MAX and (width == 0) == (height == 0),
          "icon size", width, height)
    same("bytes of pixels", len(out) - at, width * height * 4)
    pixels = [(w >> 24, w >> 16 & 255, w >> 8 & 255, w & 255)
              for (w,) in struct.iter_unpack("=I", out[at:])]
    check(all(max(p[1:]) <= p[0] for p in pixels), "a colour brighter than its opacity")
    return texts[0], texts[1], width, height, pixels


def read(path, size=48):
    done = run(path, str(size))
    same(f"exit status ({done.stderr.decode(errors='replace').strip()})", done.returncode, 0)
    return parse(done.stdout)


def refused(path, what):
    done = run(path, "48")
    same(f"{what}: exit status", done.returncode, 1)
    same(f"{what}: output", done.stdout, b"")
    check(done.stderr.strip(), what + ": nothing said on stderr")


def red_corner(what, got, size=48):
    _, _, width, height, pixels = got
    same(what + ": size", (width, height), (size, size))
    same(what + ": bottom right", pixels[-1], (255, 255, 0, 0))
    same(what + ": top left", pixels[0], (0, 0, 0, 0))


# ---- the tests ----

def test_arguments():
    version = run("--version")
    same("--version status", version.returncode, 0)
    check(re.fullmatch(rb"quoin-appimage [0-9a-z-]+\n", version.stdout), version.stdout)
    for args in ([], ["x"], ["x", "0"], ["x", str(ICON_MAX + 1)], ["x", "-1"], ["x", "4x"],
                 ["x", ""], ["x", "48", "y"]):
        done = run(*args)
        same(f"{args}: status", done.returncode, 2)
        same(f"{args}: output", done.stdout, b"")
        check(b"usage" in done.stderr, args, "no usage")


def test_compressions():
    icon = corner_icon(noise=3 * 4096 + 1234)       # three whole blocks and a fragment
    files = {"app.desktop": DESKTOP, "usr/share/icons/app.png": icon, "AppRun": "#!/bin/sh\n"}
    # Enough names that the image's own tables take more than one block.
    files.update({f"usr/lib/a rather long name for library number {i}.so": str(i) for i in range(600)})
    links = {".DirIcon": "usr/share/icons/app.png"}
    for comp in ("gzip", "zstd", "xz"):
        for options in (["-b", "4096"], ["-b", "4096", "-no-fragments"], ["-b", "1M"],
                        ["-noI", "-noD", "-noF"]):
            what = f"{comp} {options}"
            got = read(appimage(files, links, comp, *options))
            same(what, got[:2], ("Test App", "1.2.3"))
            red_corner(what, got)
    refused(appimage(files, links, "lzo"), "lzo, which isn't supported")


def test_links():
    icon = corner_icon()
    base = {"app.desktop": DESKTOP, "usr/share/x.png": icon}
    for target in ("usr/share/x.png", "./usr/share/../share/x.png", "/usr/share/x.png"):
        red_corner(target, read(appimage(base, {".DirIcon": target})))
    chain = {f"l{i}": f"l{i + 1}" for i in range(6)}
    red_corner("a chain", read(appimage(base, {**chain, "l6": "usr/share/x.png", ".DirIcon": "l0"})))
    # Out of the image, round in a loop, to a folder, to nothing: no icon, the rest still read.
    outside = write("outside.png", icon)
    for links in ({".DirIcon": "../../../../../.." + outside}, {".DirIcon": outside},
                  {".DirIcon": "a", "a": "b", "b": "a"}, {".DirIcon": "usr"},
                  {".DirIcon": "usr/share/x.png/y"}, {".DirIcon": "nothing"}):
        got = read(appimage(base, links))
        same(str(links), (got[0], got[1], got[2]), ("Test App", "1.2.3", 0))


def test_text():
    def names(desktop, want, file="app.desktop"):
        same(repr(desktop[:80]), read(appimage({file: desktop}))[:2], want)
    entry = "[Desktop Entry]\n"
    names(entry + "Name=  Spaces  \nX-AppImage-Version= 7 \n", ("Spaces", "7"))
    names(entry + "Name=Só ünïcode 日本\n", ("Só ünïcode 日本", ""))
    names(entry + r"Name=a\tb\nc\sd" + "\n", ("a b c d", ""))
    names(entry + "Name=" + "é" * 500 + "\n", ("é" * 200, ""))
    names(entry + "Name=\nX-AppImage-Version=1\n", ("", "1"))
    names(entry + "# a comment\n\nName[fr]=Non\nX-AppImage-Version=2\n", ("", "2"))
    names("Name=Too early\n" + entry, ("", ""))
    names("[Other]\nName=Other\n" + entry + "Name=Right\n[More]\nName=Wrong\n", ("Right", ""))
    names("nonsense", ("", ""))
    names("", ("", ""))
    names(entry + "Name=Twice\nName=Second\n", ("Second", ""))
    names(entry + "Name=Folder is not a file\n", ("", ""), "x.desktop/y")
    names(entry + "Name=Deep\n", ("", ""), "usr/app.desktop")
    names(entry + "Name=Big\n" + "#" * 70000 + "\n", ("", ""))     # over 64 KiB: not read
    same("no .desktop file", read(appimage({"AppRun": "x"})), ("", "", 0, 0, []))


def test_metainfo():
    desktop = "[Desktop Entry]\nName=Meta App\n"
    meta = "usr/share/metainfo/org.ex.App.metainfo.xml"
    def release(version):
        return f'<component><releases><release version="{version}"/></releases></component>'
    cases = [
        (meta, '<?xml version="1.0"?><component><id>org.ex.App</id><releases><release '
               'version="26.3.0" date="2026-10-18"><description><p>x</p></description></release>'
               '<release version="1.0"/></releases></component>', "26.3.0"),
        ("usr/share/metainfo/org.ex.App.appdata.xml", release("2.4.1"), "2.4.1"),
        ("usr/share/appdata/org.ex.App.appdata.xml", release("0.9"), "0.9"),
        ("usr/share/metainfo/other.metainfo.xml", release("5"), ""),
        (meta, "<component><releases><release date='1' version='2.5'/></releases></component>", "2.5"),
        (meta, '<component><x><releases><release version="6"/></releases></x></component>', ""),
        (meta, '<component><releases></releases><release version="7"/></component>', ""),
        (meta, '<component><releases><x><release version="6"/></x></releases></component>', ""),
        (meta, '<component><!-- <release version="1"/> --><releases><release version="8"/>'
               '</releases></component>', "8"),
        (meta, release("1 &amp; &lt;2&gt; &#51;"), "1 & <2> 3"),
        (meta, release("a\nb\tc"), "a b c"),
        # Broken after the release: it still counts. Before it is complete: nothing.
        (meta, '<component><releases><release version="3.1"/></releases><oops></component>', "3.1"),
        (meta, '<component><releases><release version="3.1"', ""),
        (meta, "", ""),
        (meta, "<!-- " + "x" * 300000 + " -->" + release("9"), ""),      # over 256 KiB: not read
    ]
    for path, xml, want in cases:
        same(f"{path}: {xml[:90]}", read(appimage({"org.ex.App.desktop": desktop, path: xml}))[:2],
             ("Meta App", want))
    both = {"org.ex.App.desktop": desktop + "X-AppImage-Version=1.2.3\n", meta: release("9")}
    same("the .desktop file's version first", read(appimage(both))[1], "1.2.3")


def test_icons():
    def shown(icon, size=48, name=".DirIcon", desktop=DESKTOP):
        return read(appimage({"app.desktop": desktop, name: icon}), size)
    def solid(what, icon, want, box=(48, 48)):
        _, _, width, height, pixels = shown(icon)
        same(what + ": size", (width, height), box)
        same(what + ": middle", pixels[height // 2 * width + width // 2], want)
    red = (255, 255, 0, 0)
    solid("RGB", png(64, 64, lambda x, y: RED[:3], 2), red)
    solid("grey", png(64, 64, lambda x, y: (128,), 0), (255, 128, 128, 128))
    solid("grey and opacity", png(64, 64, lambda x, y: (255, 0), 4), (0, 0, 0, 0))
    palette = struct.pack(">I", 3) + b"PLTE" + b"\xff\0\0" + struct.pack(">I", zlib.crc32(b"PLTE\xff\0\0"))
    solid("palette", png(64, 64, lambda x, y: (0,), 3, extra=palette), red)
    solid("16 bits", png(64, 64, lambda x, y: (255, 255, 0, 0, 0, 0), 2, 16), red)
    solid("wide", png(128, 64, lambda x, y: RED), red, (48, 24))
    solid("tall", png(32, 128, lambda x, y: RED), red, (12, 48))
    solid("smaller than asked", png(16, 16, lambda x, y: RED), red)
    half = shown(png(64, 64, lambda x, y: (255, 0, 0, 128)))[4][24 * 48 + 24]
    check(half[0] == 128 and abs(half[1] - 128) <= 1 and half[2:] == (0, 0), "half opaque:", half)
    svg = ('<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">'
           '<rect width="100" height="100" fill="#f00"/></svg>')
    solid("SVG", svg, red)
    solid("SVG with a declaration", '<?xml version="1.0"?><!-- c -->' + svg, red)
    # One size asked, one given, at both ends.
    for size in (1, ICON_MAX):
        same(f"size {size}", shown(corner_icon(), size)[2:4], (size, size))
    # Named by the .desktop file's Icon key, when there is no .DirIcon.
    red_corner("app.png", shown(corner_icon(), name="app.png"))
    same("Icon with a folder", shown(corner_icon(), name="usr/app.png",
                                     desktop=DESKTOP.replace("Icon=app", "Icon=usr/app"))[2], 0)
    # What can't be shown costs only the icon.
    other = write("other.png", png(64, 64, lambda x, y: RED))
    gif = (b"GIF89a\1\0\1\0\x80\0\0\xff\0\0\0\0\0,\0\0\0\0\1\0\1\0\0\2\2D\1\0;")   # sound, but not an icon's kind
    bad = {"GIF": gif, "text": "not an icon", "empty": "",
           "PNG cut in its header": corner_icon()[:20],
           "over 4 MiB": corner_icon(noise=(4 << 20) + 1),
           "SVG cut short": svg[:60]}
    for what, icon in bad.items():
        got = shown(icon)
        same(what, (got[0], got[1], got[2]), ("Test App", "1.2.3", 0))
    # An SVG that names a file outside gets nothing of it.
    pulls = svg.replace("<rect", f'<image width="100" height="100" href="file://{other}"/><g').replace(
        'fill="#f00"/>', "/>")
    got = shown(pulls)
    same("an SVG's outside file: texts", got[:2], ("Test App", "1.2.3"))
    check(all(p[1] == 0 for p in got[4]), "an SVG showed a file from outside")


def test_not_appimages():
    folder = tree({"app.desktop": DESKTOP})
    good = image(folder)
    refused(write("plain.txt", b"hello"), "text")
    refused(write("empty", b""), "an empty file")
    refused(write("unmarked", program_part(b"\0\0\0") + good), "a program that isn't marked")
    refused(write("type1", program_part(b"AI\x01") + good), "type 1")
    for mark in (b"XI\x02", b"AX\x02"):     # each byte of the mark counts by itself
        refused(write("half-marked", program_part(mark) + good), f"marked {mark!r}")
    refused(write("bare", program_part()), "nothing after the program")
    refused(write("junk", program_part() + os.urandom(5000)), "no image after the program")
    refused(write("image-only", good), "an image alone")
    refused(folder, "a folder")
    refused(os.path.join(TOP, "missing"), "a missing file")


def test_damaged():
    """One byte wrong, or cut short: an answer in the right form or a refusal, never a crash."""
    files = {"app.desktop": DESKTOP, "x.png": corner_icon(noise=5000), "usr/a/b/c": "deep"}
    program = program_part()
    paths = []
    for comp in ("gzip", "zstd", "xz"):
        good = image(tree(files, {".DirIcon": "x.png"}), comp, "-b", "4096")
        # The superblock's every byte; the tables at the end, where a wrong byte matters; the rest.
        spots = [*range(96), *range(max(96, len(good) - 700), len(good), 7), *range(96, len(good), 397)]
        for at in spots:
            bad = bytearray(good)
            bad[at] ^= 0x5A
            paths.append(write(f"{comp}-flip{at}", program + bad))
        for cut in range(0, len(good), 499):
            paths.append(write(f"{comp}-cut{cut}", program + good[:cut]))

    def one(path):
        name = os.path.basename(path)
        done = run(path, "16")
        check(done.returncode in (0, 1), name, "exit status", done.returncode,
              done.stderr.decode(errors="replace")[-600:])
        if done.returncode == 0:
            parse(done.stdout)
        else:
            same(name + ": output", done.stdout, b"")
        return done.returncode
    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        ends = list(pool.map(one, paths))
    check(0 in ends and 1 in ends, "every damaged image ended the same way:", set(ends))


def main(tests):
    """Runs `tests`, a dict that may hold more than those, and says how it went; 1 if any failed."""
    tests = [(n, f) for n, f in tests.items() if n.startswith("test_")]
    only = sys.argv[1:]
    failed = 0
    print(f"1..{len(tests)}")
    for number, (name, test) in enumerate(tests, 1):
        label = name.removeprefix("test_").replace("_", "-")
        if only and label not in only:
            print(f"ok {number} {label} # SKIP")
            continue
        try:
            test()
            print(f"ok {number} {label}", flush=True)
        except Exception as why:        # a test's own bug must fail it as well
            failed += 1
            print(f"not ok {number} {label}", flush=True)
            for line in f"{type(why).__name__}: {why}".splitlines():
                print("# " + line, flush=True)
    shutil.rmtree(TOP)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(globals()))
