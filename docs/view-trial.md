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

## Again on `816aca8`, the same day

Against Quoin `f2e34f106d6e`, the same way: 12 starts, 5 × 60 scrolls, 2 memory runs each (they agree to
2%). The laptop was idle; its load was 4 at the start and 1.4 at the end. Memory after 5 s idle.

| | C | Paranoid UI | before |
|---|---|---|---|
| **Memory**, 1,000 files, 700×440 | 9.4 MB | 3.0 MB | 4.2 MB |
| … maximised | 9.5 MB | 9.5 MB | 17.1 MB |
| … one Chinese name, 700×440 | 11.1 MB | 5.2 MB | 23.5 MB |
| … one Chinese name, maximised | 11.2 MB | 11.7 MB | 36.3 MB |
| … 100,000 files, 700×440 | 27.2 MB | **33.6 MB** | 34.8 MB |
| … 100,000 files, maximised | 27.2 MB | **40.0 MB** | 47.6 MB |
| **Start**, 1,000 files | 447 ms | 166 ms | 144 ms |
| **Scrolling**, input to picture, usual window | 19.3 ms | 1.8 ms | 1.9 ms |
| … maximised | 51 ms | 7.3 ms | 8.5 ms |

**Reading it**
- The two failures of the first trial are gone: equal when maximised, and 4% more with a Chinese name,
  inside the 5% the plan allows. What the trial leaves out (toolbar, menus, more icons) still has to fit;
  maximised, there is no room left for it.
- What remains there is the window's picture: 1920×1080×4 is 8 MB, private. GTK's is in the X server, where
  it can't be counted without root, so C's true figure is probably larger.
- 100,000 files is Quoin's own to solve (R3): the trial keeps each name as a String.
