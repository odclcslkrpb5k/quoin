# Trial of Paranoid UI's view, 2026-12-22

A throwaway Compact view on Paranoid UI `475326f` against Quoin `a01dd514d95b` (C, GTK 3), on the
user's desktop: 1920×1080, xfwm4 with compositing, X11, the same font, folder and icon size. Taking
turns; medians. Input is real wheel events (XTest); times are read from the screen, not the programs.

**The trial is only the list.** It has no toolbar, status line, selection, menus, git or file watching,
and holds five icons. Those will cost something, so its start and memory are a floor. It lists and
sorts the folder in its own simple way. Scrolling is the fairest comparison.

| | C | Paranoid UI |
|---|---|---|
| **Start**, 1,000 files, to names on screen (20 runs) | 394 ms | 144 ms |
| … 100,000 files (10 runs) | 660 ms | 441 ms |
| **Scrolling** 100,000 files, input to picture, usual window (10 × 60) | 18.8 ms | 1.9 ms |
| … maximised | 47 ms | 8.5 ms |
| Frames shown for 250 wheel steps in 2 s, usual window | 116 | 249 |
| … maximised | 46 | 229 |
| Processor time per step, usual window | 6.5 ms | 1.3 ms |
| … maximised | 6.6 ms | 7.1 ms (five times the frames) |
| **Memory**, 1,000 files, 700×440 (3 runs) | 9.4 MB | 4.2 MB |
| … maximised | 9.5 MB | **17.1 MB** |
| … one Chinese name, 700×440 | 11.1 MB | **23.5 MB** |
| … one Chinese name, maximised | 11.2 MB | **36.3 MB** |
| … 100,000 files, 700×440 | 27.0 MB | **34.8 MB** |
| … 100,000 files, maximised | 27.0 MB | **47.6 MB** |

Memory is private + swapped + shared with X (memfd) + the client's pixmaps in X. The rest of the X
server's growth can't be read without root, so C's part there may be larger than shown.
C against itself (every other run) differed by up to 4.4%.

**Reading it**
- Speed: passes, by far more than what the trial leaves out could cost.
- Memory: fails in large windows and with fallback fonts. The window's picture is held twice (about
  7 MB each, maximised); a fallback font is held whole.
- 100,000 files: the trial's names are plain Strings; Quoin's compact storage is still to come.

**Found on the way**
- Paranoid UI doesn't set `_NET_WM_PID`.
- C Quoin crashed when `git` ended without a word (fixed, `/git/silent-failure`).
- GTK 3 here decodes icons through a sandboxed helper (glycin). It may be part of why C
  starts slowly; not measured.
