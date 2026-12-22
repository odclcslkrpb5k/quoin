# Quoin: port from C and GTK 3 to Rust and Paranoid UI

Approved by the user, 2026-12-22. Red-teamed the same day by four reviewers; what that changed is
marked **[RT]** and listed at the end. Progress and lessons: `docs/claude-notes.md`,
`docs/rust-migration.md`.

## Context

Quoin works well as it is, but it is C (26,400 lines in `src/*.c`, about 240 test scenarios), and you want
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
| Same UI and CLI | **[RT]** A checklist made from the source as well as the tests (tooltips, selectable text, tab reordering and more have no test today). Every row ends as same, changed or dropped, and dropped needs your yes. Every C test scenario has a Rust counterpart, proven by breaking the code under it. Same shortcuts, menus, layout, config file, `--select`, `host:folder`. The look is Paranoid UI's Classic style, compared side by side with today's. Every difference is listed for you. |
| Performance as good or better | On your desktop, C and Rust runs interleaved: time to first frame, memory per window, scrolling. **[RT]** Memory counts private, swapped and shared-with-X memory, in fresh windows, at the usual size and maximised. "Worse" means the median of 20 interleaved pairs is worse by more than 5% or the C-against-C noise, whichever is larger. In the container: 100k files (C: first data 5.7 ms, full listing 390 ms, 153 bytes per entry, new file shown in 11 ms). **If one is worse, I stop and show you the numbers.** |
| Security better | No `unsafe` in our crates, checked by the gate. **No C library in any Quoin program except glibc and the compiler's own `libgcc_s`** (Rust's panic handling needs it): GTK, GLib, Pango, Cairo, gdk-pixbuf, zlib, zstd and liblzma all go. Files from strangers are decoded in a confined process that can only read that file, write its answer and exit. **One exception:** icon-theme PNGs, installed by you or root, are decoded in the window, with size and work limits. |

**What stays outside, honestly:** glibc; the X server; dependencies' own `unsafe`, listed and
reviewed; and separate programs (`ssh`, `git`, `curl` as now, plus those under "Desktop services").

## Approach

**Side by side, not mixed.** No C-to-Rust calls inside one program. The seams are the ones that
already exist: separate programs, and files on disk.

**The C version is the referee until it is deleted:**
1. **[RT] Tests that run the programs, written before the Rust.** Only the connection suites
   (`test-serve`, `test-conn`, `test-sshd`, `test-remote`, `test-remotewin`) judge a Rust helper
   as they are. `test-fileops` (19 scenarios) and 6 of `test-appimage`'s 7 call the C functions
   directly and would pass whatever the Rust did. So, before each helper is ported:
   - **AppImages:** the 6 become runs of `$QUOIN_APPIMAGE`, comparing its output byte for byte.
   - **File operations:** a driver with one command line, built in C and in Rust (operation, scripted
     answers, injected faults). `test-fileops` moves onto it and passes on C first.
2. **Golden files for the pure logic.** A small C program dumps results for the fuzz seeds and
   generated inputs (protocol, natural sort, clipboard formats, git parser, config, command
   templates, menus, file types, squashfs, default applications, edit records, `views.ini`). The
   Rust must match, **[RT]** except for a short list of reviewed differences: the C has bugs too.
3. **Shared files on disk stay compatible both ways:** config, `views.ini`, edit records and locks,
   the AppImage cache, the clipboard format. **[RT]** Tested with both programs running: `flock` for
   edit locks (nothing else conflicts with C's), unsent edits offered across, `views.ini` re-read
   under a lock before writing. No new key in `quoin.conf` until C is gone: C drops the whole file
   over one key it doesn't know.

**C is frozen to bug fixes** until the switch. A fix lands in both, with its test. You keep using it
as today, with Rust helpers underneath, so nothing forces the toolkit to be rushed.
**New features go only into the Rust version (user, 2026-12-22),** however small, for the whole port.

### Layout

```
crates/
  logic/     (called `core` elsewhere in this plan) paths, entries, natural sort, file types, config, commands, menus, clipboard text  (pure)
  view/      the file view's logic: geometry, selection, cursor, type-ahead, scrolling          (pure)
  proto/     the wire protocol                                              (no-panic, fuzzed)
  dbus/      a small D-Bus client                                           (no-panic, fuzzed)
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
- **View built to that review** (its `475326f`, 2026-12-22), with font fallback. **[RT]** What the red
  team found missing is agreed as the toolkit's work, not Quoin's: touchpad scrolling, tooltips,
  selectable text, tab reordering, the desktop's font and its changes, startup notification, the menu
  in text fields. It will try to hold less of a fallback font in memory (17 MB for one Chinese name).
- **What each step needs from it, every dialog, drag and drop, and how memory is counted:**
  [toolkit-needs.md](toolkit-needs.md). No window code is ported before its interface for several
  windows is settled.
- **Pinned to a full commit,** each update reviewed and recorded before adoption.
- **Gaps go to the toolkit, not around it.** I won't draw private widgets in Quoin to get by. If
  something essential is stuck, I bring you the choice.
- **No fallback to GTK (user, 2026-12-22): the move to Paranoid UI is all or nothing,** and the two
  are never mixed. So if the R0 trial misses its limits, or what R4 needs isn't there after R3, the
  answer is to improve Paranoid UI and wait; the C version stays in use meanwhile.

### Desktop services
GTK and GIO also did work no widget toolkit will replace. Each gets a small module in `desktop/`:

| Today | In Rust |
|---|---|
| Default apps, "Open With" | Our own reader of `mimeapps.list`, `mimeinfo.cache`, `.desktop` files **[RT]** and type inheritance (without it a C source opens in vim, not Mousepad). `.desktop` files only by name from the application folders, never the clicked file; arguments built without a shell. Compared with `gio mime` for every known type. Our own chooser window |
| File icons | Our own icon theme lookup. Your theme (NsCDE) is PNG at fixed sizes, 48 px included, so `paranoid-png` is enough and no SVG parser is needed in the window |
| Drives, ejecting, passwords | **Done in R3** over D-Bus, never through `gio`'s or `udisksctl`'s text, which contains names that a stranger's stick can choose. It asks gvfs's volume service, as GTK did, and not UDisks2 itself: the same devices with the same names, and the word of an unmount *before* it happens |
| Phones | The same service lists them; `gio mount` opens one, and its text is only shown. Not tried with a phone yet |
| Notifications | Over D-Bus, with today's escaping and replacing |
| Reconnecting after sleep or network change | **[RT]** The same two D-Bus signals as today; the clock alone would reconnect up to 30 s later |
| Trash | **[RT]** `gio trash` in R2 (where a server has no `gio`: refused with a reason, never an offer to delete). Our own only once it passes tests on separate mounts, read back by `gio trash --list` and `--restore`: a wrong error code there makes Quoin offer permanent deletion |
| Fonts | Paranoid UI follows the desktop's font; Quoin reads no settings for it |

**Risk:** the password prompt for encrypted drives came from GTK; it needs its own dialog. Phones are
the least certain. Both are tried in R3, and I'll tell you if either can't match today.
**[RT]** The D-Bus client is our own (`crates/dbus`): the libraries bring tens of packages for five calls.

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
- **Confined:** the helper opens the file itself, read-only and without blocking, **[RT]** so a dead
  network folder hangs the helper, which has a time limit, and not the window. Then it gives up
  everything but reading and seeking in it (audio tags sit at the end; 3D files are huge), before
  the first byte is read. The answer's text goes out before any picture is decoded, so a bad icon
  costs only the icon. Cached thumbnails, which other programs write, are decoded there too. The window checks the answer: capped sections, fields and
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
  reviewed in `docs/tool-reviews.md`; plus lint set (each check of the gate proved by a planted bug, `tools/plants.txt`), `unsafe` scan, exact pins,
  cargo-deny, release-profile proof and cargo-fuzz. Mutation testing per milestone.
- **Rules that shape the code:** pure crates take the time and environment as arguments (CD-10);
  every parser counts its work and checks sizes before allocating (BD-10); the installer runs in a
  clean container from the files to be uploaded (DE-9; nothing in the build tests it today).
- **Dependencies:** `paranoid-ui`, `paranoid-codecs`, `rustix` (≥ 1.1.6), `seccompiler`; pure-Rust
  zstd and xz for AppImages; `resvg` for AppImages' SVG icons, only in the confined helper.
- **[RT] Dependencies' build code can't touch the repo.** Crates run code while they are compiled, and
  today's container can write to `.git` and `./build`, which then run outside it. So: source mounted
  read-only, only `out/` writable; crates fetched when the image is built, from the lockfile; every
  crate with build code listed, and a new one fails the gate. In place before the first `cargo build`.
- **[RT] A panic is a failed job, never a silent one:** a worker's panic becomes an error in its window
  and its temporary file is removed. "Carry on", "done" and "failed" are different types: mixing them
  up is how the C lost files.
- **[RT] Two things need `unsafe` or a program:** names of users and groups (`getent`), and detaching
  children from the terminal (a tiny mode of our own binary). Decided in R0.
- **[RT] `check-binary.sh` gets Rust rules:** position-independent, read-only relocations, no
  executable stack, allowed libraries only. Lost with stable Rust, and accepted: stack protector and
  CET, which guard against the memory errors safe Rust rules out, but not those in dependencies.
- **[RT] Also needed:** SHA-256, MD5 (thumbnail names), gzip and PNG writing, XML, Unicode
  normalisation and time zones. Each goes through the dependency review.
- **Unchanged:** `./build check`, `publish`, `install`; everything in Docker; no CI and no git hooks.

## Milestones
Each ends with `./build check` passing, a push, an updated findings log, and news to Paranoid UI.

**R0. Baseline, foundation, requirements**
- Measurement harness and the C baseline on your desktop, with Paranoid UI's gallery measured beside
  it. It flashes windows, so I'll ask for a quiet moment.
- Workspace, gate, golden-file dumper, tool reviews. **[RT]** The gate finds its root from its own
  location (the scripts say `/src`, so `prove-checks` would test the wrong tree), and has a quick
  form per crate.
- **[RT] The trial that could hold up the port: done, 2026-12-22** ([view-trial.md](view-trial.md)).
  Speed passes easily; memory doesn't yet in large windows or with a fallback font, which is with
  Paranoid UI. Nothing in it holds up R1 to R3.
- **[RT]** The two sets of tests that run the programs, passing on C.
- Quoin's requirements to Paranoid UI (below), including its window tests as a checklist.
- The user-visible behaviours with no recorded decision, listed for you to confirm.

**R1. `quoin-appimage`,** confined before it reads anything; same output, so the C window doesn't
change. → *Published; you use it.*

**R2. `quoin-serve`** (`core`, `proto`, `fs`, `peer`, `serve`).
- File operations are where a bug could lose data, so they get the most: every C test, random
  operations compared between C and Rust on identical trees (contents, modes, owners, times, xattrs,
  hard links, and what was left behind after an error), and fault injection.
- **[RT] What a comparison of results can't see:** the order of writes, flushes and deletions, checked
  from a system-call trace; and killing it at each step, after which every file exists whole in at
  least one place. Run on ext4, btrfs and FAT, not only in the container.
- With no GLib, I'll try a fully static binary. **[RT]** It would start on old systems nothing was
  tested on, and before Linux 5.8 a failed write can go unreported just before a move deletes the
  original. So the server checks for a minimum kernel and refuses below it.
- **[RT]** The build string says which implementation answers, or a test could pass by talking to a C
  server left on the other machine.

→ *Published; your ssh folders use it.*

**R3. Everything behind the window** (`client`, `view`, `desktop`, `details`). Tested without a
display, including against the C `quoin-serve`. The file view's logic is drawn into Paranoid UI's
off-screen canvas with 100k files, so its speed is known before the window exists.

**R4. The window** (`app`), following the toolkit:
- *After its M2:* one window with the file view (Compact, Icons, git colours), scrolling, keys, menus,
  clipboard. You can try it as a viewer.
- *After its M2.5:* several windows and dialogs. **[RT]** Still a trial for browsing: no path, progress
  or tabs yet.
- *After its M3, first half:* tabs, path bar, status bar, jobs, Properties (showing what it shows
  today). The first `quoin-next` you can use for real.
- *Second half:* drag and drop, devices, remote folders, editing.
- The GUI tests are ported scenario by scenario, with real X input, a real window manager, and a
  separate clipboard owner for big pastes.

**R5. The switch**
- Installed beside the C version as `quoin-next`, sharing your config, for as long as you want.
  **[RT]** In its own folder with its own helpers: sharing one `quoin-serve` would break remote
  folders for whichever program was installed first.
- Independent review of file operations, remote access and the helpers; performance and parity tables.
- **On your yes:** `quoin` becomes the Rust build, `quoin-appimage` becomes `quoin-inspect`, the C
  sources and tools are deleted, and it's published. The last C release stays available.
- **[RT] Going back must work:** the installer takes its file list from the release (today it asks for
  fixed names, which the renamed helper breaks). Tested: install Rust, go back to C, run both.
- **[RT]** The Rust benchmark, its limits and the golden files are in the gate before the C goes, or
  nothing would guard R6.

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

**Stretch goal, much later (user, 2026-12-22): right-to-left text.** Until then such names show, but
not in the right order. Typing other alphabets, dead keys included, isn't needed.

**R7. Hand over the lessons** and retire the C notes.

**Effort: [RT]** more than the 10–15 hours first written here, mostly in gate runs, and unmeasured until
R0 has timed the combined C and Rust gate and one mutation run; I'll give you a figure then. Paranoid
UI's M2 and M3, and your trial in R5, set the calendar.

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
  - The old program's tests judge the new one only where they run the program; count them first.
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
- **R1, R2:** the suites that run the programs pass with the C and the Rust helpers; golden files
  match; file-operation results are identical except for reviewed differences; a real sshd; your
  `~/Applications` and a real ssh folder.
- **R3–R5:** the scenario checklist is complete; screenshots compared; the performance table from
  your desktop; a memory stick, a phone and an encrypted drive; your own use of `quoin-next`.
- **R6:** hostile and truncated pictures, decompression bombs, hostile captions, a helper that
  crashes or hangs (the window never waits); EXIF compared with `exiftool`.

## Red team, 2026-12-22
Four reviewers (tests, data loss, security, parity and speed), told to break the plan; main claims
checked against the code. **It holds in outline:** separate programs first, the order of milestones,
the locks, and version checks between client and server. What didn't hold is marked **[RT]** above.

**Found in the C itself, and fixed there first:** two ways a move to another disk deleted a file that
hadn't been copied (`docs/claude-notes.md`). "Results identical to C" would have carried both into the
Rust.

**Still to test, from reading only:** copying onto an NFS folder may always fail (the C asks for a
rename mode NFS refuses); trash on btrfs subvolumes; hung network folders; an encrypted drive.
