# Quoin: port from C and GTK 3 to Rust and Paranoid UI

Approved by the user, 2026-12-22. Progress and lessons: `docs/claude-notes.md`,
`docs/rust-migration.md`.

## Context

Quoin works well as it is, but it is C (26,400 lines in `src/*.c`, 215 test functions), and you want
to build on `paranoid-codecs`, which is all Rust. The port also ends a class of risk: today, memory
safety rests on sanitizers, fuzzing and analyzers rather than on the language.

It is one codebase: the Rust grows in this repo, and the C is deleted at the switch.

**Your decisions (2026-12-21 and 22)**
- **The toolkit is Paranoid UI**, not GTK. Quoin is its first application and helps shape it.
- **Helpers first:** `quoin-appimage` and `quoin-serve` ship in Rust before the window does.
- **Images:** thumbnails in the Icons view; picture details and read-only EXIF in Properties.
- **Properties becomes a framework:** code for a file format adds its own fields or tabs. Pictures
  now; audio, 3D models and others later, without touching the window.
- **"No thumbnails, ever" is dropped, not bent.** It had two reasons, security and speed, and
  `paranoid-codecs` was written to fix both. They become the conditions thumbnails must meet (R6).
- **Stretch goal:** Properties shows a folder's total size, counted live.

**Needed from the user before R5:** a licence for Quoin, which has none. (`paranoid-codecs` is MIT,
and Paranoid UI has been since `c5a3465`, 2026-12-22.)

## Acceptance criteria, made measurable

| Yours | How it is judged |
|---|---|
| Same UI and CLI | Every C test scenario has a Rust counterpart (a checklist, compared by script). Same shortcuts, menus, layout, config file, `--select`, `host:folder`. The look is Paranoid UI's Classic style, compared side by side with today's. Every difference is listed for you. |
| Performance as good or better | On your desktop, C and Rust runs interleaved: time to first frame, own memory per window (9–14 MB in your 5 open windows today), scrolling. In the container: 100k files (C: first data 5.7 ms, full listing 390 ms, 153 bytes per entry, new file shown in 11 ms). **If one is worse, I stop and show you the numbers.** |
| Security better | No `unsafe` in our crates, checked by the gate. **No C library in any Quoin program except glibc:** GTK, GLib, Pango, Cairo, gdk-pixbuf, zlib, zstd and liblzma all go. Files from strangers are decoded in a process that can only read that file, write its answer and exit. |

**What stays outside, honestly:** glibc; the X server; dependencies' own `unsafe`, listed and
reviewed; and separate programs (`ssh`, `git`, `curl` as now, plus those under "Desktop services").

## Approach

**Side by side, not mixed.** No C-to-Rust calls inside one program. The seams are the ones that
already exist: separate programs, and files on disk.

**The C version is the referee until it is deleted:**
1. **Its tests judge the Rust helpers unchanged,** through `QUOIN_SERVE` and `QUOIN_APPIMAGE`
   (`tests/meson.build`): `test-serve`, `test-conn`, `test-sshd`, `test-remote`, `test-remotewin`,
   `test-appimage`.
2. **Golden files for the pure logic.** A small C program dumps results for the fuzz seeds and
   generated inputs (protocol, natural sort, clipboard formats, git parser, config, command
   templates, menus, file types, squashfs). The Rust must match; the files outlive the C.
3. **Shared files on disk stay compatible both ways:** config, `views.ini`, edit records and locks,
   the AppImage cache.

**C is frozen to bug fixes** until the switch. A fix lands in both, with its test. You keep using it
as today, with Rust helpers underneath, so nothing forces the toolkit to be rushed.

### Layout

```
crates/
  core/      paths, entries, natural sort, file types, config, commands, menus, clipboard text  (pure)
  view/      the file view's logic: geometry, selection, cursor, type-ahead, scrolling          (pure)
  proto/     the wire protocol                                              (no-panic, fuzzed)
  fs/        scanner, inotify, file operations, trash, git status, running programs, downloads
  peer/      asking, answering, remote jobs        (shared by quoin and quoin-serve)
  serve/     bin quoin-serve
  details/   what Properties shows, as data: sections, fields, typed values                     (pure)
  formats/   one module per kind of file: appimage, image; later audio, 3D  (no-panic, fuzzed)
  squashfs/  exif/                                                          (no-panic, fuzzed)
  helper/    the one confined program that runs `formats` (quoin-appimage until R5, then quoin-inspect)
  desktop/   what GTK and GIO did besides widgets: applications, icon theme, devices, notifications
  client/    connections, folder model, jobs, edits
  app/       bin quoin: the only crate that names paranoid-ui
  lint-canary/
```

- **Built for the toolkit's shape from the start.** It has no callbacks: input becomes a value of our
  `Message` type, and one `update` handles it and never blocks. So all logic is pure code that takes
  events and returns state, tested without a display, and `app` stays thin.
- **What carries over from C by design, not by line:** generation handles (`src/dirmodel.c`), scroll
  anchoring (`src/view.c`), the inotify hub's shared-watch rules (`src/inotify-hub.c`), copy/replace
  safety rules (`src/fileops.h`), session limits for remote reads (`src/peer.c`). Each has a test to
  port first.
- **What disappears with GTK:** `lifetime.c`, the UI-thread analysis, and the clipboard bug we just
  fixed, which came from asking inside a callback.

### Working with Paranoid UI
It is at milestone 1 (`5e7fdd8`): one window, labels, buttons, text fields. **It can't host Quoin
yet;** its own plan puts the file view, scrolling, images, clipboard and menus in M2, and tabs,
dialogs, several windows and drag and drop in M3.

- **R0–R3 don't need it,** and are more than half the work.
- **I shape it with evidence, not patches:** Quoin's requirements (below), Quoin's window tests as its
  acceptance list, early trial builds, and measurements on your real desktop, which it has never run
  on. That repository belongs to its own session; I send proposals and leave its code alone.
- **Agreed with its session (2026-12-22, `2f32b0b`; its record is its `docs/quoin.md`):** the
  app-drawn widget has the shape of Quoin's `view`, and I review the trait before it's built on;
  `Proxy` will belong to the program, not a window; font fallback is in M2; several windows and
  dialogs become an M2.5, enough for a first trial. Quoin scales its own images, keeps the git tints
  (choosing by `Theme::is_dark()`), and calls the toolkit's width function instead of keeping a table.
- **Its view interface reviewed** (its `docs/view.md` at `04279c4`, 2026-12-22). Asked for before it's
  built: messages from `layout` (visible range, pruned selection); several ordered messages per
  event; `update_view` saying what changed instead of always laying out; a font generation number, so
  cached widths survive a resize. X11 now, Wayland later: no screen positions or X event times in its
  interface, so none in Quoin's `view` either.
- **Themable since `9219dca`** (2026-12-22): a theme is a value that can change while the program runs,
  with Classic the default. Quoin never hard-codes a colour or a measure: it reads `ui.theme()`, and
  asks for a field where one is missing.
- **Pinned to a full commit,** each update reviewed and recorded before adoption.
- **Gaps go to the toolkit, not around it.** I won't draw private widgets in Quoin to get by. If
  something essential is stuck, I bring you the choice.

### Desktop services
GTK and GIO also did work no widget toolkit will replace. Each gets a small module in `desktop/`:

| Today | In Rust |
|---|---|
| Default apps, "Open With" | Our own reader of `mimeapps.list` and `.desktop` files; our own chooser window |
| File icons | Our own icon theme lookup. Your theme (NsCDE) is PNG at fixed sizes, 48 px included, so `paranoid-png` is enough and no SVG parser is needed in the window |
| Devices, phones, ejecting | The `gio` and `udisksctl` programs, run as we run `git` today; mounts watched through `/proc/self/mountinfo` |
| Notifications | The `notify-send` program |
| Reconnecting after sleep or network change | The clock jump after sleep, plus today's retry timer |
| Trash | Our own, by the freedesktop spec, checked against GIO's |
| Fonts | `fc-match`, as Paranoid UI does |

**Risk:** the password prompt for encrypted drives came from GTK; it needs its own dialog. Phones are
the least certain. Both are tried in R3, and I'll tell you if either can't match today.

### File formats and the Properties window
**A format module describes a file; it never draws anything.** It returns sections of typed fields,
and the window lays them out. No format's code runs in the window's process.

```rust
trait Format {
    fn accepts(&self, mime: &str, head: &[u8]) -> bool;
    fn details(&self, file: &mut Source, budget: &mut Budget) -> Result<Vec<Section>, Refused>;
    fn thumbnail(&self, file: &mut Source, size: u32, budget: &mut Budget) -> Result<Option<Picture>, Refused>;
}
struct Section { key: Key, title: Text, place: Place, fields: Vec<Field> }  // Place: General | OwnTab
struct Field   { key: Key, label: Text, value: Value }
enum Value { Text, Number, Bytes, Dimensions, Duration, Time, Fraction, Position, List, … }
```

- **Typed values, formatted in one place:** a duration or a size looks the same whichever format it
  came from, and a new kind of value is a compiler error until the window can show it.
- **A fixed list compiled in, no plugins.**
- **One module gives details and thumbnail,** so audio can later offer cover art and a 3D model a
  rendered view through the same door.
- **Confined:** the helper gets the open file read-only and can seek in it (audio tags sit at the end;
  3D files are huge), and nothing else. The window checks the answer: capped sections, fields and
  text, with hidden or direction-changing characters shown as escapes, since a photo's caption is a
  stranger's text.
- **Never in the way:** the General page appears at once. A format's tab says "Reading…" until its
  answer comes, and says so if the file is damaged.
- **Fields can change after they appear,** marked "still counting" or "final" (for folder totals).
- **Same look when there's nothing to add:** no tab bar, exactly as now. A photo looks like this:

```
[ General ] [ Image ]
  Dimensions   4032 × 3024 (12.2 MP)        Camera        Canon EOS R6
  Format       JPEG, progressive            Lens          RF 24-105mm F4
  Colour       8 bits, Display P3           Exposure      1/250 s, f/5.6, ISO 400
```

- **Adding a format** is one module, one line in the list, a fuzz target and sample files; a test
  fails if any is missing. **Two from the start, on purpose** (pictures and AppImages), so the
  framework doesn't quietly become picture-shaped.

### Gate and standard
Held to the Paranoid standard and its Rust appendix **as of `e7bbe77` (2026-12-22)**, re-read at the
start of every milestone. Rust starts at the full level, with no baseline of tolerated findings.
- **The standard's shared Rust tools** (`prove-checks`, `panic-sites`, `rust-checks`), pinned and
  reviewed in `docs/tool-reviews.md`; plus lint set, lint canary, `unsafe` scan, exact pins,
  cargo-deny, release-profile proof and cargo-fuzz. Mutation testing per milestone.
- **Rules that shape the code:** pure crates take the time and environment as arguments (CD-10);
  every parser counts its work and checks sizes before allocating (BD-10); the installer runs in a
  clean container from the files to be uploaded (DE-9; nothing in the build tests it today).
- **Dependencies:** `paranoid-ui`, `paranoid-codecs`, `rustix` (≥ 1.1.6), `seccompiler`; pure-Rust
  zstd and xz for AppImages; `resvg` for AppImages' SVG icons, only in the confined helper.
- **Unchanged:** `./build check`, `publish`, `install`; everything in Docker; no CI and no git hooks.

## Milestones
Each ends with `./build check` passing, a push, an updated findings log, and news to Paranoid UI.

**R0. Baseline, foundation, requirements**
- Measurement harness and the C baseline on your desktop, with Paranoid UI's gallery measured beside
  it. It flashes windows, so I'll ask for a quiet moment.
- Workspace, gate, golden-file dumper, tool reviews.
- Quoin's requirements to Paranoid UI (below), including its window tests as a checklist.
- The user-visible behaviours with no recorded decision, listed for you to confirm.

**R1. `quoin-appimage`,** confined before it reads anything; same output, so the C window doesn't
change. → *Published; you use it.*

**R2. `quoin-serve`** (`core`, `proto`, `fs`, `peer`, `serve`).
- File operations are where a bug could lose data, so they get the most: every C test, random
  operations compared between C and Rust on identical trees (contents, owners, times, xattrs, hard
  links), and fault injection.
- With no GLib, I'll try a fully static binary, which would run on any x86-64 Linux machine.

→ *Published; your ssh folders use it.*

**R3. Everything behind the window** (`client`, `view`, `desktop`, `details`). Tested without a
display, including against the C `quoin-serve`. The file view's logic is drawn into Paranoid UI's
off-screen canvas with 100k files, so its speed is known before the window exists.

**R4. The window** (`app`), following the toolkit:
- *After its M2:* one window with the file view (Compact, Icons, git colours), scrolling, keys, menus,
  clipboard. You can try it as a viewer.
- *After its M2.5:* several windows and dialogs: the first `quoin-next` you can use for real.
- *After its M3:* tabs, path bar, status bar, dialogs and jobs, Properties (showing what it shows
  today), drag and drop, devices, remote folders, editing.
- The GUI tests are ported scenario by scenario, with real X input, a real window manager, and a
  separate clipboard owner for big pastes.

**R5. The switch**
- Installed beside the C version as `quoin-next`, sharing your config, for as long as you want.
- Independent review of file operations, remote access and the helpers; performance and parity tables.
- **On your yes:** `quoin` becomes the Rust build, `quoin-appimage` becomes `quoin-inspect`, the C
  sources and tools are deleted, and it's published. The last C release stays available.

**R6. File formats: pictures and AppImages**
- **Pass conditions:** *security:* `paranoid-codecs` only (newest reviewed commit), inside the
  confined helper. *Speed:* first frame, scrolling and the 100k numbers don't change with thumbnails
  on; measured on 1,000 camera photos.
- **Thumbnails in the Icons view:** JPEG, PNG and GIF, upright per EXIF, only for cells you can see,
  shared freedesktop cache. Other formats keep generic icons until `paranoid-codecs` reads them.
- **Image tab:** dimensions, format, colour, animation; then EXIF: camera, lens, exposure, date,
  orientation, location. Read-only until `paranoid-codecs` can write. **AppImage tab** too.
- **Damaged pictures: your call, asked then.** My default is your choice for Cartouche: show what
  decodes, and have Properties say the file is damaged.
- **Proof the framework is general:** a throwaway WAV module that touches nothing outside `formats`.
- Local files only at first.

**Stretch goal: folder totals in Properties**
- A **Contents** row that counts while you watch, then settles:
  `12.4 GiB in 48,210 files, 3,105 folders (counting…)`, including all sub-folders. Its own worker,
  redrawn about four times a second, stopped when the window closes. Remote folders are counted there.
- **Stated in the window where it matters:** links aren't followed; a hard-linked file counts once;
  other disks mounted inside are left out and named; unreadable folders are reported; size on disk is
  shown when it differs noticeably.
- **When files change:** once settled, a change directly in that folder starts a quiet recount.
  Changes deeper down show when you reopen the window: watching every sub-folder could use up a
  system-wide limit your whole desktop shares.
- Checked against `du`, with files appearing and vanishing mid-count.

**R7. Hand over the lessons** and retire the C notes.

**Effort:** roughly 10–15 hours of my own time, over half of it gate runs. Two things set the calendar
instead: Paranoid UI's M2 and M3, and your trial in R5.

## Quoin's requirements for Paranoid UI
Sent 2026-12-22, with the theme roles the file view needs.

1. **File view.** *Events:* press with click count, release, motion, wheel (any direction scrolls the
   one way the content goes), keys with modifiers and text, focus, resize, drag enter/motion/leave/
   drop. *Drawing:* filled rectangles, one-pixel lines, a dotted focus outline, images with alpha,
   clipping, text in four styles (plain, bold, italic, both), shortened **in the middle**, and wrapped
   to two centred lines. *Speed:* 100,000 items, drawing only what's visible, constant time per frame.
   Cheap text measuring matters most: column widths need every name's width.
2. **Icons.** Reading the icon theme is a must, but PNG only: your theme has PNGs from 16 to 256 px.
   Quoin finds and decodes them; the toolkit only needs to draw RGBA images.
3. **First day against later.** A usable trial needs M2 plus several windows and dialogs. The switch
   needs everything in Quoin's window tests. Can wait: session handling, animations, mnemonics.
   **Font fallback can't wait:** a file name that shows as boxes is a file you can't recognise.
4. **Easy to miss:**
   - Pressing an already selected item must not change the selection until release, or dragging several
     files is impossible. Drags start past a small distance; near an edge the view scrolls every 40 ms.
   - Shortcuts must not fire while a text field has the keyboard: Delete there would trash files.
   - The scroll position belongs to the content, not to pixels, or a resize moves what you see.
   - **The program outlives its windows:** a copy goes on after the last window closes, so messages
     from workers can't end with a window.
   - Clipboard: several formats offered at once, including our own; big transfers in chunks both ways
     (tested at 3 MB, four in a row); data decided when asked for, not before.
   - Drag out: the data may arrive late, as remote files are fetched during the drag. Drag in: a menu
     (Move / Copy / Cancel) opens at the pointer after the drop.
   - Launched apps need a fresh user timestamp, or the window manager opens them behind.
   - Mouse buttons 8 and 9 go back and forward wherever the pointer is.
   - Title, icon, class and process ID for the taskbar.
5. **Proposed for its design:** the app-drawn widget takes events and returns state, as Quoin's `view`
   does; `Ui` stays testable without a display; and Quoin's 22 window, 10 view and 9 device scenarios
   become its acceptance list for M2 and M3.

## Findings for the Paranoid standard
The standard says nothing yet about moving a codebase from one language to another (checked at
`e7bbe77`). `docs/rust-migration.md`, started in R0, records it in the standard's own proposal form:
claim, ladder rung, evidence, incident, prior art, public-safe wording. Sent at the end of each
milestone; the standard reproduces each claim and decides.
- **Also counted:** which C controls the language made unnecessary, which still need a Rust
  equivalent, and which defects the port finds in the C.
- **First entries, from planning:**
  - The old program's tests judge the new one unchanged wherever a process boundary separates them.
  - A port turns every accident of the old code into apparent intent: find each policy's decision, or
    ask again (AG-17).
  - A toolkit also supplied desktop services (default apps, devices, notifications, icons). List them
    before replacing it: they were invisible in the plan until the toolkit changed.
  - Toolkit behaviour (GTK 4 misreading chunked clipboard transfers) can rule out a target whatever
    the language.
  - A crate's name doesn't tell you the toolkit version (`gtk` is GTK 3), and an "unmaintained"
    advisory can be withdrawn: read the manifest and the advisory, not the reputation.

## Files
- **New:** `Cargo.toml`, `crates/**`, `rust-toolchain.toml`, `clippy.toml`, `deny.toml`, `fuzz/`,
  `tests/golden/`, `tools/plants.{txt,sh}`, and in `docs/`: `rust-plan.md` (this plan),
  `rust-migration.md`, `adding-a-format.md`, `dependencies.md`, `tool-reviews.md`, `panic-sites.txt`.
- **Changed:** `build`, `tools/in-container.sh`, `tools/check-binary.sh` (what each program may link),
  `Dockerfile`, `install.sh`, `README.md`, `CLAUDE.md`, `docs/claude-notes.md`.
- **Deleted at R5:** `src/`, C tests, `meson.build`, `meson.options`, `.clang-tidy`, `.clang-format`,
  the C-only tools.
- **To reuse:** Cartouche's `probe/` and lint set; Jackstay's `confine()`
  (`crates/thumbnail/src/lib.rs`); `tests/fake-ssh`, `tests/http-server.py`, and all fuzz seeds.

## Verification
- **Every milestone:** `./build check` from a clean tree, `prove-checks` for new controls, and a
  mutation run with the misses read.
- **R1, R2:** the unchanged C suites pass with the Rust helpers; golden files match; C and Rust
  file-operation results are identical; a real sshd; your `~/Applications` and a real ssh folder.
- **R3–R5:** the scenario checklist is complete; screenshots compared; the performance table from
  your desktop; a memory stick, a phone and an encrypted drive; your own use of `quoin-next`.
- **R6:** hostile and truncated pictures, decompression bombs, hostile captions, a helper that
  crashes or hangs (the window never waits); EXIF compared with `exiftool`.
