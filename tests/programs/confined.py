#!/usr/bin/env python3
"""What the kernel holds quoin-appimage to while it reads a stranger's file, read from /proc in the
middle of its answer. What its filter lets through is tested beside it: crates/helper/src/confine.rs.
Prints TAP.
"""

import os
import re
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import appimage as made    # its AppImages and its checks


def status_of(pid):
    with open(f"/proc/{pid}/status", encoding="ascii") as f:
        return dict(line.rstrip("\n").split(":\t", 1) for line in f if ":\t" in line)


def test_confined():
    path = made.appimage({"app.desktop": made.DESKTOP, ".DirIcon": made.corner_icon()})
    # The answer is four times what a pipe holds: once it has started, the program waits for us.
    with subprocess.Popen([made.PROGRAM, path, str(made.ICON_MAX)], stdin=subprocess.DEVNULL,
                          stdout=subprocess.PIPE) as program:
        start = os.read(program.stdout.fileno(), 1)
        status = status_of(program.pid)
        with open(f"/proc/{program.pid}/limits", encoding="ascii") as f:
            limits = {m[1]: (m[2], m[3]) for m in re.finditer(r"^Max (.+?)  +(\S+) +(\S+)", f.read(), re.M)}
        rest = program.stdout.read()
    made.same("exit status", program.returncode, 0)
    made.same("icon", made.parse(start + rest)[2:4], (made.ICON_MAX, made.ICON_MAX))
    # Docker filters everything in it, this script too: the program has to add one of its own.
    made.same("system-call filters", int(status["Seccomp_filters"]),
              int(status_of("self")["Seccomp_filters"]) + 1)
    made.same("no new privileges", status["NoNewPrivs"], "1")
    made.same("threads", status["Threads"], "1")
    for what, most in {"address space": 512 << 20, "cpu time": 10, "core file size": 0, "processes": 0}.items():
        made.same(what, limits[what], (str(most), str(most)))


if __name__ == "__main__":
    sys.exit(made.main(globals()))
