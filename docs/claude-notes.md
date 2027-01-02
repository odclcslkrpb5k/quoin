# claude-notes

**QUOIN IS RUST (switched 2026-12-27, on the user's yes).** The C is gone from the tree: last commit with it 09f72a39d3d3, last C release 12ca6dbb3924.
Much below is about the C version (GTK, meson, analysis.py, check-source, gbk_ names, src/*.c, tests/test-*.c): history, true only of that. What the user
decided about BEHAVIOUR still holds, unless docs/parity.md says otherwise. Of `quoin-next` only `./build trial` is left: the next version, to try beside
the installed one. `quoin-appimage` is now `quoin-inspect`; "the rust service" of compose is now `build`; `./build rust` is `./build check`.
"No thumbnails, ever" (below) is DROPPED by the user: its reasons were security and speed, and paranoid-codecs fixes both; they are now the conditions
for thumbnails (R6 in docs/rust-plan.md). Toolkit: Paranoid UI (its own session, "Paranoid UI toolkit", cloud; reach it with SendMessage by name, read
answers with list_events). User: "You will help shape this new toolkit" (its working list: docs/toolkit-needs.md; keep it true): send evidence and
requirements, never edit its repo.

NAME: **Quoin** (user, 2026-10-14; was gbk-file). Sister project gbk-markdown -> "Galley".
Binary `quoin`, quoin.desktop, app id io.github.odclcslkrpb5k.Quoin (= icon name, like
Galley's io.github.odclcslkrpb5k.Galley), config ~/.config/quoin/quoin.conf
(old gbk-file/gbk-file.conf moved across once by gbk_config_path_in), repo
github.com/odclcslkrpb5k/quoin, installer env QUOIN_*; install.sh removes an old gbk-file
install under the same prefix and moves the inode/directory default (default prefix only).
Code prefix gbk_/Gbk stays. ICON (2026-10-14): data/icons/io.github.odclcslkrpb5k.Quoin.svg,
Galley's sibling (48 grid, tile #e9eff7 + navy #1f3b63 border, mid #3f6aa6): folder +
wedge. Installed to hicolor/scalable/apps; release asset; window default icon name. Local checkout dir is still ~/Projects/gbk-file.

Durable context for Claude. Read this first every session. Keep it current.

## Ground rules (from user, 2026-10-10)
- Filesystem writes: ONLY inside this repo. Nothing in ~/.claude memory, /tmp, etc.
- Durable context lives here (docs/claude-notes.md), not in Claude's memory system.
- Claude handles git. Push to main whenever appropriate. No branches/PRs (solo project).
- No CI. Builds are entirely local.
- Versions are tied to git hashes (no semver tags).

## Project
gbk-file: from-scratch Thunar clone for the user's own daily use. Linux / X11 / Xfce.
User has run Thunar ~10 years with an unchanged config and uses few of its features.

Primary goal: maximum performance in every scenario + minimal memory footprint.

## Decided
- Rust + Paranoid UI (2026-12-22; was C + GTK3, decided 2026-10-10).
- Quality bar: "no crashes, ever". Use the Hierarchy of Defect Controls ladder
  (hierarchy-of-defect-controls plugin); every safety measure must be Engineer rung or
  better (Eliminate > Substitute > Engineer). Name the rung when proposing a control.
- Event-driven fs change updates (files created by other apps appear without refresh).
- No thumbnails, ever.
- File type by filename extension only. No content sniffing.
  No extension -> default "unknown" type. All of these configurable later:
  - dotfiles (.bashrc) = no extension -> unknown
  - longest glob match (.tar.gz beats .gz), from shared-mime-info globs2
  - case-insensitive
  - no-extension + exec bit -> "executable" type (mode bits free from statx)
- Double-click executable: runs it. Script (by extension) -> runs in configured terminal so
  stdout/stderr visible. Extensionless executables / AppImage -> run directly, no terminal.
  Right-click menu: "Execute" and "Execute in Terminal" to override per-invocation.
- Non-executable script: double-click -> default app. Right-click still offers "Execute" and
  "Execute in Terminal" (run via per-extension interpreter map in config, e.g. sh->sh,
  py->python3; never chmod the file).
- Config: two terminal entries. Terminal= (F4, open in dir) and TerminalRun= (run a script,
  e.g. xfce4-terminal --hold --working-directory=%d -x %f).
- Sort by modified: newest first, folders still first.
- Delete/trash/paste-conflict behavior: follow Thunar (Shift+Del confirms; untrashable ->
  offer permanent delete; paste conflicts -> replace/skip/rename/apply-to-all dialog).
- Config format: GLib GKeyFile (.desktop-style). Decided 2026-10-10.
- Clipboard/edit keys: Ctrl+C/X/V, Delete -> trash (freedesktop spec), Shift+Delete -> permanent. F2 rename.
- VIEW: Thunar "Compact view" at lowest zoom ONLY. No other view modes, ever.
  (names flow top->bottom in columns, columns left->right, horizontal scroll)
- Sort default: name, case-insensitive, folders first. Also sort by last-modified,
  switchable from the empty-space right-click menu.
- Selection: click, Shift+click, Ctrl+click, arrows, Shift+arrows, Ctrl+arrows (move focus
  without selecting), Space (toggle focused). NO rubber-band/drag-select.
- Type-ahead: typing jumps to first match. Used frequently.

## Open questions

## Feature inventory (user, 2026-10-10; "not exhaustive, muscle memory")
- F4: open terminal in cwd. Terminal command configurable (user uses xfce4-terminal).
- Ctrl+H: toggle hidden files.
- Alt+Left / Alt+Right: history back/forward. Alt+Up: parent dir.
- Arrow keys: move selection.
- Ctrl+C "and friends": copy/cut/paste etc. (clipboard must interop with other apps:
  x-special/gnome-copied-files + text/uri-list).
- Double-click: execute, or open with default handler (mimeapps.list via GAppInfo).
- Right-click item: action menu. Right-click empty space = menu for cwd as a folder.
- Configurable filetype-based menu actions (e.g. archive extraction). Uses this a lot.
- Plus from screenshot: tabs, button path bar w/ edit-location toggle, status bar, hamburger menu.
- Command execution rule (Eliminate shell injection): never pass through a shell; parse the
  template to argv once, substitute placeholders per-argument.

## Architecture notes (proposed, not final)
- Bypass GIO for listing: getdents64 + statx on worker thread, compact arrays.
- Custom virtualized view widget (cairo/Pango), not GtkTreeView/GtkIconView.
- Raw inotify fd on GLib main loop (g_unix_fd_add), batch events per frame; not GFileMonitor.
- Icons: per-type, rendered once per size, cached.
- Precomputed natural/casefold sort keys.
- Type table built from /usr/share/mime/globs2 at startup.

## User's current Thunar setup (docs/thunar.png)
- No menubar (hamburger button instead), no toolbar, no side pane.
- Path bar as buttons (home/gbk > Projects > gbk-file), pencil = edit location, computer icon at right.
- Tabs.
- Status bar: "1 folder | Free space: 40.9 GiB".
- Retro-ish theme (salmon/tan, bold monospace-ish labels) — theme fidelity likely matters.

## Build environment (decided 2026-10-10)
- Everything (build, tests, analyzers, fuzzers) runs in a Docker image defined in-repo.
  Workstation installs must not matter. Host has Docker 29.8 (rootless). Host = Ubuntu 26.04.1.
- Base image ubuntu:26.04 pinned by digest so the binary links against the same
  glibc/GTK as the host. Rebuild image when host distro upgrades.
- Build system: meson + ninja.
- User is not a C programmer; relies on me for C good practice. Correctness/safety > convenience.

## Local toolchain (2026-10-10, host — only for reference now)
gcc 15.2 (default -std=gnu23, has -fanalyzer, -fhardened, -fzero-init-padding-bits),
glibc 2.43, GTK 3.24.52, GLib 2.88, meson + ninja.
NOT installed: clang, clang-tidy, valgrind, cppcheck, AFL++. (User must install; I can't write outside repo.)

## GTK3 status
3.24.52 (Mar 2026); upstream moved to one release/year, crash/important fixes only.
Stable target, no new features coming. Fine for us.

## Safety plan (proposed 2026-10-10, awaiting user OK)
Eliminate:
- No thumbnails/sniffing -> no decoder code of ours. No plugins of our own. (GTK itself still
  dlopens theme engines/IM modules. -z nodlopen is in the OpenSSF set but ld emits no NOOPEN
  flag for our PIE executable — effectively a no-op; harmless.)
- File entries live in per-directory-load storage, referenced by (generation,index) handles,
  never raw pointers held across main-loop iterations -> stale-entry UAF can't exist.
- GTK touched only from main thread; workers send self-contained messages (owned copies).
- Filenames are opaque bytes; display strings made once via g_filename_display_name.
Substitute:
- gnu23: nullptr, constexpr, [[nodiscard]], {} init, <stdckdint.h> ckd_* for size math.
- GLib containers/strings; g_autofree/g_autoptr/g_steal_pointer/g_clear_*; G_DECLARE_FINAL_TYPE.
- GSlice is just malloc since GLib 2.76: use g_new/g_free, not g_slice.
Engineer:
- -Werror always (solo, never distributed). Big warning set incl. -Wconversion,
  -Wjump-misses-init (catches goto past g_auto vars), -Wshadow, -Wvla, -Wnull-dereference,
  -Wswitch-enum, -Wmissing-prototypes, -Wstrict-prototypes, -Wcast-qual, -Wformat=2.
- poison.h: #pragma GCC poison strcpy strcat sprintf vsprintf strncpy gets strtok atoi...
- Build variants: debug(ASan+UBSan, no FORTIFY), analyze(-fanalyzer, must be clean),
  release(OpenSSF 2026-08-20 TL;DR set + -fhardened-ish, FORTIFY=3, auto-var-init=zero).
- Tests run with G_DEBUG=fatal-warnings,fatal-criticals: any g_return_if_fail = failure.
- Stress tests: scanner vs. concurrent create/delete/rename storms; inotify overflow (IN_Q_OVERFLOW).
- Signal/source lifetime (user said close this gap, 2026-10-10):
  Eliminate: all signal connections + idle/timeout sources go through our wrapper module
  (owner-scoped; auto-disconnect/remove when owner OR instance is disposed, via weak refs).
  Engineer: lint script (runs in docker check stage) fails if raw g_signal_connect*,
  g_idle_add*, g_timeout_add*, g_source_attach appear outside the wrapper file.
  Engineer: debug builds keep a live-registration counter; tests assert zero at teardown
  and that callbacks never fire after owner dispose.
- NO git hooks / commit gating (user, 2026-10-10): repo contents don't matter, the BUILT
  binary does. Gate lives in the release build instead: it runs tests + analyzer + sanitizer
  suite and refuses to emit a binary unless all pass. Release builds refuse a dirty tree, so
  the embedded git hash fully identifies the source.
Protect (deliberate, flagged):
- -ftrivial-auto-var-init=zero, FORTIFY, stack protector: absorb residual bugs in release.
- Unavoidable exits: OOM (g_malloc aborts), X server connection loss. Not our code.

## Current state of the code (update as it changes)
`./build {debug|analyze|fuzz [s]|release|shell|image}`. Release = debug tests + analyzer +
20s fuzz per target + hardened build + tests. Tree must be clean for release.
- out/ is build output (NOT build/: the ./build script occupies that name).
- Docker here is NOT rootless: container runs with --user $(id -u):$(id -g), HOME=/tmp.
  If out/ ever ends up root-owned, delete it via the container (rm as root inside).
- meson: get_option() can't be used inside project(); option named 'version' is rejected
  -> ours is 'build_id'. Toolchain-pinned flags are required, not probed. GCC-only warnings
  are gated on cc.get_id() (clang is used only for libFuzzer builds).
- src/prelude.h is force-included (-include) in every TU: all system headers, then
  #pragma GCC poison bans. New system header? add it to prelude ABOVE the poison block.
  Macros must be #undef'd before poisoning. meson.build has configure-time probes: each
  ban must fail to compile (and a baseline must compile). Add a probe with every new ban.
  Each probe must also COMPILE with -DGBK_PRELUDE_NO_BANS (2026-11-01: '(void) alloca(4)'
  failed either way via unused-result, so it proved nothing). check-source's nobans rule
  keeps that switch out of everything but prelude.h and meson.build.
- analysis.py clang-tidy gate (2026-11-01, from Chandler): error lines count as findings
  (tool-error for unlocated ones, e.g. an unparseable .clang-tidy), and run-clang-tidy's
  per-file lines must equal compile_commands.json's files. Verified: a broken .clang-tidy
  gives tool-error findings. An unknown check NAME is silently ignored by clang-tidy
  (not caught; it just enables nothing).
- g_error is banned (its for(;;) trips -fanalyzer). Use gbk_fatal() (src/fatal.h).
- Never write "type/*" (slash-star) in comments: -Wcomment error.
- g_assert_* in tests can return (non-fatal mode): don't deref after g_assert_nonnull;
  use if (!x) gbk_fatal(...). The analyzer catches this.
- memcmp/memcpy with an empty GArray: data may be nullptr -> UB even with len 0. Guard.
- pthread_cancel/pthread_exit/g_thread_exit are banned. -fexceptions is on for every build
  EXCEPT analyze (with it, -fanalyzer reports leaks on impossible unwind paths).
- LSan: tests/lsan.supp suppresses ONLY libfontconfig (its cache is never freed). Never add
  broad suppressions (libgtk, libpango): they'd hide our own GObject leaks.
- Screenshots: GUI tests write PNGs to out/artifacts/. The Read tool shows them downscaled —
  zoom/crop with PIL before judging colours (I once "fixed" white text that was fine).

Modules (src/, all in libgbk-core except lifetime):
- lifetime: gbk_connect[_after], gbk_idle_add, gbk_timeout_add, gbk_fd_watch,
  gbk_source_cancel, gbk_lifetime_live. Only lifetime.c may use raw signal/source APIs.
  fd watches abort on G_IO_NVAL. GLib notifies weak refs in GObject's own dispose, so a
  subclass dispose that closes a watched fd must gbk_source_cancel the watch first.
- filetype: immutable atomically-refcounted ext->MIME table (GbkTypeId uint16, builtins
  0..7). gbk_type_table_new_system() reads XDG globs2 + generic-icons.
- natsort: sort keys (NFD + casefold; ASCII fast path) + natural compare (total preorder,
  fuzz-checked). Final tiebreak on raw name lives in dirmodel.
- entry: GbkEntry = one malloc (struct + name\0[display\0]key\0). statx flags
  AT_NO_AUTOMOUNT|AT_STATX_DONT_SYNC. Hidden = leading '.' or trailing '~'.
- inotify-parse: pure parser (fuzzed).
- scanner: detached worker thread per dir; owns ALL fs syscalls. Messages via GAsyncQueue +
  eventfd. CHUNK(first..last)=snapshot, DELTA, ERROR, GONE. Coalesce 10ms quiet/50ms max.
  >PENDING_MAX names or IN_Q_OVERFLOW -> rescan. Rescans must openat(dirfd,".") — NOT
  dup() (shares dir offset -> empty rescan; real bug, caught by storm test).
  Deleted/moved dir: while ANY fd holds it (ours always does) IN_DELETE_SELF is deferred,
  and plain rmdir sends NO self IN_ATTRIB (an earlier fix wrongly relied on that; a test
  helper's chmod masked it). So we also watch the PARENT for IN_DELETE|IN_MOVED_FROM of our
  basename, then confirm with still_here() (fstat nlink==0, or path no longer same inode).
  Test hooks: set_pending_max_for_test, rescans, live_workers.
  Free space: fstatvfs on the worker, carried in CHUNK(last)/DELTA messages.
- inotify-hub: ONE inotify instance per process (max_user_instances is 128/user, shared
  with the desktop). Hub thread reads it, routes by wd to GbkInotifySub buffers (mutex +
  eventfd, cap GBK_INOTIFY_MAX_PENDING -> synthetic IN_Q_OVERFLOW -> rescan). Same inode
  => same wd for several subs: add with IN_MASK_ADD (else the kernel REPLACES the mask),
  rm_watch only when the last sub leaves. Both properties mutation-tested (tests fail
  without them). Lock order: hub_lock -> sub->lock, never the reverse.
- dirmodel: GObject, signals changed/state-changed. Generational slot handles (GbkHandle:
  gen<<32|slot). Rescan = mark (epoch) and sweep at last chunk. Incremental re-sort for
  small batches, full sort otherwise; gbk_dir_model_check_order() is the oracle.
  Drains <=16 messages per wakeup then re-arms.
- command: argv templates via g_shell_parse_argv; %d %f %F %c %%; %F/%c whole-arg only;
  program literal; files always absolute (no "-rf" option injection). No shell, ever.
- config: GKeyFile at $XDG_CONFIG_HOME/gbk-file/gbk-file.conf. Strict all-or-nothing:
  any error -> defaults + all errors reported. Sections: General(Terminal, TerminalRun,
  ShowHidden, SortBy), Interpreters (ext=argv; replaces defaults; marks scripts),
  Types (ext=mime overrides, weight 1000), Action <id> (Name, Types, Directories, Command).
  docs/example.conf is loaded by a test (can't rot).

Tests: tests/test-<name>.c listed in tests/meson.build unit_tests. Fuzz targets
tests/fuzz/fuzz-<name>.c + seeds in tests/fuzz/seeds/<name>/ (replayed as tests in normal
builds; fuzz_targets list). A fuzz crash -> minimise into seeds as a regression test.
Tests run hermetic (XDG dirs point nowhere) with fatal warnings/criticals, ASan/UBSan.

Benchmarks (./build bench, release, warm cache, host fs, 2026-10-10):
  100k entries: first paint data 5.7ms, full listing 390ms, ~153 B/entry heap,
  full re-sort 66ms, live create latency ~11ms (10ms coalescing quiet period).
  Per entry: readdir 0.4us, statx 2.4us (kernel, dominant), build 0.35us, model 0.9us.
  Optimization candidate: parallel statx across a small thread pool (helps cold cache /
  network fs most). Loading re-sorts are throttled to every 100ms (order_stale).

GUI (libgbk-gui; tests under Xvfb started by in-container.sh, is_parallel:false):
- view: GbkView (css name "iconview", class "view"), GtkScrollable (hadjustment only).
  Columns flow top->bottom, left->right; per-column width = widest item, capped at
  max(240, 2/3 width), ellipsize middle. Text width: ASCII advance table + 3px slack,
  Pango only for non-ASCII; cached per slot+gen. Icons per type id via
  gtk_icon_theme_choose_icon_for_scale (specific, generic, text-x-generic).
  Selection = GHashTable of handles; pruned on model change. Signals: activate,
  selection-changed, context-menu(GdkEvent*), search-changed. Type-ahead: prefix match on
  sort keys, 1s timeout, shown in status bar.
- window: GbkWindow (GtkApplicationWindow). Actions win.back/forward/up/toggle-hidden/
  terminal/close; accels set in main.c. Up/back-to-parent focuses the child we came from.
  GONE / ENOENT / ENOTDIR -> walk up to nearest ancestor (async, one level per attempt).
- dirmodel announces state-changed only AFTER the order is updated (finish_batch).
- context: refcounted {types (system + config [Types]), config, config_errors}.
- launch (core): g_spawn_async argv, SEARCH_PATH, stdin /dev/null; GLib reaps children.
- open (core): GbkItem = owned snapshot of an entry (abs path, mime, dir/exec/script).
  gbk_open_plan: dir->ENTER, exec+script->RUN_TERMINAL, exec->RUN, else DEFAULT.
  Execute/Execute in Terminal for exec files and scripts (non-exec scripts via
  [Interpreters]). Default app via GIO, grouped per app (one launch for N files).
  Multi-selection activation skips folders until tabs exist.
- menu (core, pure): gbk_menu_entries(config, items, background). Item menu: Open, Open
  With (same-type files; window lists g_app_info_get_recommended_for_type), Execute(+Term)
  for one runnable file, Open Terminal Here for one folder, then actions matching ALL
  items. Background: Terminal Here, dir actions, Sort by Name/Date Modified, Show Hidden.
  Copy Full Path (user, 2026-10-11) on items (after Copy/Paste Into) and background (after
  Paste): plain text only, one path per line, NO trailing newline (terminal paste would run
  it); replaces our files clipboard. Window builds GtkMenu: items' data owned by menu (KEY_ITEMS snapshot), activations
  connected with window as owner; menu destroyed on idle after deactivate AND when the view
  is destroyed (GtkMenu is a toplevel: attach-widget destroy does NOT destroy it — leaked
  once, caught by the lifetime counter). Keyboard popups use gtk_get_current_event() as the
  trigger (GTK requires one).
- fileops (core, blocking, worker-only): see header for safety rules (temp+fsync+rename
  replace, O_EXCL/RENAME_NOREPLACE, dirfd/O_NOFOLLOW delete, into-itself guard, depth cap
  GBK_OPS_MAX_DEPTH, EXDEV move deletes source only after a complete copy, folder REPLACE
  = merge, paste where it came from = automatic "name (1).ext").
- job (core): GObject; worker thread + queue/eventfd; questions block the worker on a GCond
  until gbk_job_answer/cancel. Running job holds a self-ref (outlives windows).
- jobui (gui): progress window after 500ms, async question dialogs (Cancel/Skip/Keep
  Both/Replace|Merge + Apply to all; untrashable -> Delete Permanently), error dialog.
- clipboard (gui) + cliptext (core, fuzzed): x-special/gnome-copied-files, text/uri-list,
  text. Non-local file:// hosts rejected. Cut-paste clears the clipboard if ours.
- lifetime: gbk_clipboard_request(owner, cb, target, fn, data, destroy) — weak-ref owner.
  BANNED: gtk_clipboard_request_*/wait_*, gtk_dialog_run, gtk_main, g_main_loop_run.
- browser (gui): one tab = GbkBrowser (GtkBox): path, model, history, focus-on-load,
  pending select, transient message, status text. Signals path-changed/status-changed.
- pathbar (gui): toggle buttons from $HOME (else "File System" /), current pressed, deeper
  buttons kept after going up. ONE PATH BAR PER TAB, inside the browser's toolbar row
  (user, 2026-10-11: tabs ABOVE the path bar — deliberate break from Thunar, since the path
  bar's contents belong to the tab). The window puts its ☰ menu button at the start of each
  tab's toolbar row.
  Pencil / Ctrl+L -> GtkEntry (~ and relative paths), Enter navigates, Escape returns.
- window: GtkNotebook of browsers at the top (tab bar hidden with one tab),
  hamburger GMenu (new tab/window, show hidden, sort, terminal, location, close), status.
  show-hidden (bool) and sort ('name'|'modified') are stateful window-wide actions.
  Shortcut table lives in window.c: gbk_window_install_accels() — used by main AND tests
  (tests once silently had no shortcuts at all). Ctrl+T/W/N/Q/L, Ctrl+PgUp/PgDn, F2, F4,
  Ctrl+C/X/V, Delete, Shift+Delete, Ctrl+H, Alt+arrows.
  KEY ROUTING: while a GtkEditable has focus, keys go to it and window shortcuts DON'T run
  (otherwise Delete/Ctrl+V/F2 in the location bar act on files). Tested both ways.
  Several folders activated -> new tabs. Trash: no confirmation; Shift+Delete confirms.
- Mouse side buttons (user, 2026-10-12): buttons 8/9 = back/forward via two
  GtkGestureMultiPress on the window in CAPTURE phase (children like path bar buttons can't
  swallow them). GTK3 gestures aren't owned by the widget: unref'd in window dispose.
  Test sends real press/release to the view and to a path bar button (mutation-checked).
- Title bar = full path of the active folder, nothing else (user, 2026-10-11).
- Status bar (user mockup, 2026-10-12): left "4 folders · 6 files   13.1 GiB free",
  "name  28.6 KiB   … free", "3 selected  41.2 KiB   … free". Right: small buttons, never
  focusable: sort button "↑Name"/"↓Modified"/"↓Size", click cycles (table `sorts[]` in
  window.c is the single list: state string, label, tooltip); ".*" GtkToggleButton bound to
  win.show-hidden via GtkActionable (state syncs itself). win.sort ignores unknown values
  (actions are reachable over D-Bus).
- Sort by size: folders first BY NAME (dir size meaningless), files largest first, ties by
  name. Config SortBy=name|modified|size.
- Menus: gbk_menu_entries takes GbkMenuTarget (ITEMS/BACKGROUND/PATHBAR). Open in New
  Tab/Window when all items are folders (tab: switch to the first; window: one per folder).
  Path bar right-click (real button-press, tests synthesize one via
  gtk_button_get_event_window): Open, New Tab/Window, Terminal Here, Copy, Paste Into, Copy
  Full Path, actions — NO cut/trash/delete/rename (the tab is inside that folder). Menu is
  attached to the path bar (dies with it). on_menu_item holds its own ref on the items.
- User decisions 2026-10-11: no far-right terminal toolbar icon; hamburger menu contents OK
  for now; no shortcuts while the location entry has focus is correct; no middle-click
  features; hidden/sort window-wide is right.
- Synthetic key events in tests need hardware_keycode (GTK bindings use it); pick the
  keymap entry with level 0/group 0.
- Tests: test-open uses a private XDG env with a fake default app (.desktop + mimeapps.list)
  that touches marker files. Variadic nullptr terminators must be cast (C23 nullptr_t).
- main: GtkApplication NON_UNIQUE (process per invocation), argv parsed by us.

- Version: tools/in-container.sh writes $GBK_VERSION (git hash, "-dirty" suffix) to
  out/VERSION before every setup; meson.build reads it via project(version: files(...)),
  GBK_VERSION = meson.project_version(). (Was a separate build_id option -> meson summary
  printed "gbk-file undefined"; user spotted it.)
- Repo is PUBLIC (user, 2026-10-12): github.com/odclcslkrpb5k/quoin. This notes file is
  public too — keep it free of anything private.
- Distribution: prebuilt binaries (user's choice). install.sh (repo root) is THE installer:
  curl|bash downloads releases/latest (or GBK_VERSION) assets gbk-file, gbk-file.desktop.in,
  SHA256SUMS; checks Ubuntu 26.04 x86_64 (GBK_ANY_OS=1 overrides); ./build install runs the
  same script with GBK_FROM=out/dist/<hash>. ./build publish = gh release create <hash>
  --latest (needs HEAD on origin/main, refuses existing). Other distros: deferred by user.
- ./build install [prefix] (HOST side, default ~/.local — the one command writing outside
  the repo; only the USER runs it with the default prefix; I test with a prefix under out/).
  Refuses dirty tree; needs out/release/released == HEAD hash (written only after the full
  release gate passes; setup() deletes it on any rebuild, e.g. bench), else runs release.
  Checks binary --version == HEAD, then cp+rename (atomic) binary and data/gbk-file.desktop.in.
- View scroll position is CONTENT-anchored (anchor_index/offset/end), restored by every
  update_adjustment; only real scrolling (value-changed outside `adjusting`) records it.
  Why: GtkScrolledWindow allocates the child once WITHOUT the hscrollbar, then with it, and
  the transient layout (more rows, shorter content) clamped the pixel value -> couldn't
  reach the end (user bug 2026-10-12). Overlay scrolling OFF for the view's scroller (an
  overlay bar covered the bottom row). Width cache keyed by slot+gen is per MODEL: cleared
  in gbk_view_set_model (stale widths truncated "movies" to "m…s"). All mutation-checked.
- Alt+Home = home folder (win.home), of the machine that is looked at. Alt+H = the user's own on this machine, always
  (user, 2026-12-30).
- Status bar right-click (user, 2026-10-12) = the active tab's background menu. Status bar
  is wrapped in a GtkEventBox (visible window, so tests can target its GdkWindow). Every
  context menu is now destroyed with its TAB too (KEY_BROWSER is borrowed; the status bar
  outlives tabs) — mutation-checked by closing the tab with the menu open.
- BUILT 2026-10-12 (user's choices: Apply button, no Ctrl+Shift+N, Executable on every
  regular file):
  * fileops: gbk_ops_create (mkdirat / openat O_EXCL|O_NOFOLLOW, never replaces),
    gbk_ops_set_executable (+x where r / clear all x; regular files only, follows links),
    gbk_ops_set_permissions (rwx only, keeps 07000), gbk_ops_info (statx incl. btime,
    symlink: target's details + link_target; dangling: the link's), gbk_ops_numbered_name.
  * job: GbkJobKind (COPY..INFO) separate from GbkOpKind; worker switch; info result via
    gbk_job_info. Executable job on several files asks Skip/Cancel per failure.
  * Background menu starts "Create Folder… | Create File…"; name suggestion from the MODEL
    (no syscalls on main thread), "(n)" if taken; shared name_dialog (rename/create).
  * props.c: GbkProps window (not an app window: no accels), info job on open and after
    Apply; perms editable only by owner/root; Escape/Close; destroy_with_parent.
    Alt+Enter = win.properties (selection of 1, or the folder). Properties also in item
    (single), background and path bar menus.
- DRAG AND DROP (user, 2026-10-13: "careful"; real failure mode = accidental moves into a
  subfolder). dnd.{h,c} shared helpers. OUT: uri-list + text, actions COPY|MOVE|LINK|ASK,
  NO drag_data_delete ever (never delete because a target asked). Press on a selected item
  defers select-only to release (multi-drag). IN (view + path bar buttons): flags 0 (all
  ours); drop target = folder item under pointer else view's folder; from same view: not
  into a dragged item, not onto own folder (status 0). drag_data_received: finish(success,
  del=FALSE) at once, then emit "drop"; window ALWAYS asks: Move Here / Copy Here / - /
  Cancel, popup_at_pointer with the current event (SelectionNotify) as trigger. Dropped
  back into their own folder: "Already in this folder", no menu. Edge autoscroll.
- COPY = cp -a (user): keep_owner (EPERM -> group only -> nothing), keep_xattrs (fd or l*
  variants; ACLs ride along), chmod AFTER chown, times incl. symlinks (AT_SYMLINK_NOFOLLOW),
  dirs' metadata after contents, hard links via Ctx.links "dev:ino"->first copy, mknod for
  FIFO/socket/dev. Sparse not preserved.
- TESTING DnD: in-GTK synthetic events can START a drag but never drive it (GTK grabs the
  pointer at the X server). Real test uses XTest (libxtst-dev in image, gui tests link
  x11+xtst): fake motion/buttons at root coords. Synthetic drag + gtk_drag_cancel leaves
  icon popups mapped forever -> don't. GTK keeps empty 1x1 popups at -99,-99 for DnD IPC:
  "no popups" checks must ignore childless popups. Xvfb has no WM: windows stack at 0,0.
- DnD PHASE 8 (2026-11-01): GbkDragOut (dnd.c) owns a drag out: LOCS target first
  (x-special/quoin-locations, any machine), uri-list only when local or a remote download
  was started (files, ≤ GBK_DND_FETCH_MAX 64 MiB), text = paths / host:path. Download =
  FETCH job at drag start into gbk_edits_cache() mkdtemp dirs, no UI (questions answered
  Cancel); untaken → cancelled + removed at drag end (on "finished" if still running:
  tests must wait no_jobs before counting cache dirs). ask_drop checks
  gbk_job_transfer_refusal before the menu. Tests: gbk_view_drag_out_for_test +
  gbk_drag_out_data, gbk_view_drop_locs_for_test (test-remotewin drag-and-drop).
- PHASE 9 (2026-11-01): RemoteCommand actions (RUN op, runcmd.c in serve core) and A → B
  through the laptop (answerer session `via`). Details: docs/remote-plan.md "As built in
  phase 9". Tests: test-remotewin between-machines ("ws" and "ws2" are both this machine
  under fake-ssh) and actions-there (exact error messages: check-source bans strstr on
  error messages; zombies count as ended via /proc state). Protocol version 3.
- GIT STATUS (user, 2026-11-01; status only, NO git commands in menus: "I vastly prefer to
  have Claude manage git"). Colours (user): untracked pale blue, new+staged light green,
  staged yellow, unstaged orange (also when partly staged: user chose), conflict red (user
  chose), all bold; ignored italic. Folders roll up the most urgent state inside (user
  chose; ignored never rolls up; wholly untracked/ignored dirs inherit to their contents).
  Status bar: branch + short status (w->git label, right side); selected item's state in
  the left text. Properties: Git / Branch / Last commit rows (GbkFileInfo.git, filled in
  gbk_ops_info, so the server fills it too).
  Safety (user chose "neutralise"): git.c gbk_git_find refuses repos not owned by euid,
  network/FUSE/removable fs types (statfs magic list) and /media, /run/media; always
  `-c core.fsmonitor=false --no-optional-locks`, env without GIT_*, GIT_OPTIONAL_LOCKS=0.
  Code: git.{h,c} (serve_lib: parser fuzzed as fuzz-git, roll-up, find, runner with
  cancel fd + timeout + 64 MiB cap), gitwatch.{h,c} (serve_lib: thread per folder like
  scanner; inotify on gitdir + gitdir/logs, ignores *.lock; quiet 200 ms / max 1 s; never
  busier than half the time; posts newest result only). browser.c git_start/stop, pokes on
  model change when READY and on window focus-in. view: Style enum with ascii advance
  tables per style (bold/italic measured without Pango), gbk_view_set_git compares before
  invalidating widths. Image now has the git package. Tests: test-git (incl. a real merge
  conflict + linked worktree), test-window /window/git (pixel colours, live `git add`,
  props); mutation-checked: ignoring gitdir events, not drawing the colour. Fuzzing found
  "? x//" accepted (empty name in roll-up) in 20 s: seed crash-double-slash.
  REMOTE (built 2026-11-01, proto v4): serve.c runs a GbkGitWatch beside each WATCH's
  scanner (poked on DELTA), sends GBK_MSG_GIT on the watch channel (split by name budget,
  GIT_MORE on all but the last; conn.c joins pieces per watch on the main thread).
  INFO carries GbkFileInfo.git (INFO_HAS_GIT). Not-a-repo results carry nothing else (the
  decoder refuses otherwise), so "git not installed" is repo=false WITHOUT an error.
  GbkDirModel now owns git for both kinds ("git-changed", gbk_dir_model_git, local poke on
  its own DELTAs); browser only displays. tests/testgit.h = the one git helper for tests.
  Tests: test-proto git round trip/split/refused + info-git, test-serve /serve/git,
  test-remotewin /remotewin/git-there (mutation: server never sending GIT fails it).
- DROP = OPEN (user, 2026-11-15): remote files dropped onto apps are watched edits; see
  remote-plan.md "After phase 9". Test lesson: gbk_edits_count in test-remotewin isn't 0
  at a test's start (earlier tests leave UNKNOWN-app watches that last while a window is
  open): count relative to the start, and close the window before waiting for none.
- ICONS VIEW (user, 2026-11-21; rox-filer as prior art): stage 1 built: GbkView `grid`
  mode (fixed cells icon + max(icon, 56) wide, 2-line centred labels, WORD_CHAR wrap,
  middle ellipsis; vadj scrolls, hadj held 0; arrows swap axes; GBK_MOVE_COLUMN = one line
  across), browser picks per folder: views.ini choice (viewstate.c, XDG_STATE_HOME, keys
  URI-escaped) > IconFolders > Compact; scroller policy per mode. win.view ('icons' |
  'compact'), Ctrl+1 / Ctrl+3 as Thunar (Ctrl+2 left for a detailed list). Config IconSize
  (16..256, default 48), IconFolders (~ expanded, canonical). User decisions: general per-
  folder view (not a launcher mode); labels = AppImage Name + version, else filename; 48
  default; read inside AppImages in a fuzzed helper process, cached, generic icons until
  found, failing safe. Remote: doesn't need to be perfect (generic icons).
  STAGE 2 built (2026-11-22): squashfs.c (squashfs 4.0 reader, gzip/zstd/xz, offsets
  checked, 64 MiB decompression cap per image, 65536 names, 8 links, 256 path steps,
  links stay inside the image; absolute links start at the image's top), appimage.c (ELF
  section-header end = image start, needs "AI\x02" at e_ident[8..10]; .desktop Name /
  X-AppImage-Version / Icon; .DirIcon else <Icon>.png/.svg), appimage_lib linked ONLY into
  quoin-appimage + tests + fuzzer. Helper (appimage-main.c): no_new_privs, RLIMIT_CORE 0,
  CPU 10 s, AS 512 MiB (not under ASan: it reserves TBs), NO RLIMIT_FSIZE (glycin hands
  images to its sandboxed decoders via memory files: SIGXFSZ otherwise). Decodes PNG
  (signature) or SVG ("<svg" in the first KiB) with gdk-pixbuf, writes appimage-out.h's
  format (magic, name, version, w, h, premultiplied ARGB32); appimage-out.c (core) parses
  it strictly (every pixel premultiplied). Shipped: build/publish/install.sh/check-binary
  allowlist. Tests build real images with mksquashfs (-processors 1). Fuzz: fuzz-appimage.
  cppcheck needs plain code here: g_bytes_get_size, not the out-param; no const laundering.
  STAGE 3 built (2026-11-22): capture.c (shared spawn+poll+timeout+cap runner; git.c
  uses it too), appicons.c (per-view worker started on first want; ini cache
  ~/.cache/quoin/appimage/<md5 uri>.ini with MTime ns, Size, Name, Version, Icon, Failed,
  Reader=GBK_VERSION so failures are retried by a new build; thumbnail
  ~/.cache/thumbnails/large/<md5 uri>.png with Thumb::URI/MTime/Size, validated on load;
  helper asked at 256 px, fitted to icon px * scale). view.c app_info() asks while drawing
  grid cells of local *.AppImage regular files; apps_reset on set_model / set_mode /
  dispose. Labels "Name Version" (version dropped if already in the name). Names sort by
  file name still. Pango hyphen insertion off for names. Tests: test-window
  /window/appimages (real AppImage via tests/testappimage.h, broken one, cache reuse =
  no new helper runs).
  VERSIONS (2026-11-22, after the user's real ~/Applications showed none for FreeCAD,
  OrcaSlicer, Snapmaker Orca): label version = gbk_appimage_version_in_name(file name)
  (appimage-out.c, core; first '_'/'-'/' '-delimited part of digits with a '.', optional
  v, pre-release mark alpha/beta/rc/pre/preview/dev/nightly) ELSE X-AppImage-Version ELSE
  AppStream metainfo (helper: usr/share/metainfo/<desktop id>.{metainfo,appdata}.xml,
  usr/share/appdata; first <component><releases><release version>; GMarkup, 256 KiB).
  Why filename first: metainfo is coarse (FreeCAD 26.3rc2 says 26.3.0; Snapmaker alpha
  and release both 2.4.1); OrcaSlicer has no version inside at all. Cache now valid only
  when Reader == GBK_VERSION (any entry, not just Failed): a new Quoin rereads once.
  NOT DONE (offered): .desktop Exec matches for ~/bin executables; Ctrl+scroll zoom.
  FLAKE seen once (2026-11-21, full check): /scanner/large-directory "main loop blocked for
  322 ms by on_scanner_wake" under ASan with the whole suite running; 6/6 alone and the
  rerun passed. If it recurs: look at DRAIN_BUDGET x chunk size per wakeup, not the limit.
  RECURRED 2026-11-22 with /window/open-folder-elsewhere too (279 ms): the host had load
  ~11 on 8 cores from the user's other work (java, freecadcmd). Check `uptime` before
  chasing a stall. Own share reduced: test-appimage's mksquashfs uses one core.
  THIRD time (2026-11-22, 306 ms) -> Engineer fix: the stall watch (lifetime.c) now judges
  WORK by the main thread's CPU time against GBK_STALL_MS, and wall time against 4x that
  (blocked callbacks). Alone the test never passed 60 ms. Tested: /lifetime/stall/* (work
  aborts, a short wait doesn't, a long wait does; each in a subprocess).
- DEVICES (user, 2026-10-15: Thunar's sidebar Devices list, in the ☰ menu; user chose ONE
  "Devices" submenu, each device a submenu Open / Unmount / Eject|Safely Remove). devices.{h,c}
  (core, GIO only): GbkDevices per window wraps GVolumeMonitor (gvfs udisks2 if installed,
  else unix mount table); listing = drives' volumes, driveless volumes, volumeless unshadowed
  mounts; skipped if nothing can be done. "File System" (/) is ALWAYS first, Open only, even before the
  monitor starts (user 2026-10-15: "No devices" looked wrong; Thunar lists it). No placeholder. Menu ids are a never-reused counter; unknown ids do
  nothing (actions reachable over D-Bus). Labels double "_" (mnemonics). Started
  GBK_WINDOW_DEVICES_DELAY_MS (300) after the window opens: g_volume_monitor_get costs ~20 ms
  of sync D-Bus with gvfs. "pre-unmount"(root) signal (ours AND gvfs mount-pre-unmount): window
  moves tabs under root to dirname(root). Unmount/eject then WAIT until
  gbk_scanner_busy_under(roots) is false (scanner keeps a live-worker registry; up to
  GBK_DEVICES_RELEASE_MS) — our own dirfd would make it EBUSY. Mutation-checked with
  gbk_scanner_set_release_delay_for_test (without the delay the race always won and the
  mutation survived). Async ops hold a GWeakRef on the window. FAILED_HANDLED/CANCELLED
  errors are not shown (GtkMountOperation already did). gtk_mount_operation_new does a SYNC
  session-bus call and g_criticals without a bus -> the container now runs a private
  dbus-daemon (Dockerfile dbus-daemon; in-container.sh start_x). tests/test-devices.c fakes
  GVolumeMonitor/GVolume/GMount (folders as mounts). Fake fail code 0 == G_IO_ERROR_FAILED:
  0 means "succeed" there (bit me once).
- PARANOID C (2026-10-16/17): the user (via the paranoid-typescript session) asked to adopt the
  standard's draft C/GTK appendix and report back. Full record: docs/paranoid-c-adoption.md.
  What now exists: ./build check (compose.yaml; release = check + stamp); meson.build warning
  flags each with a fixture (a flag that does nothing fails configure); prelude refuses
  G_DISABLE_*; tools/check-binary.sh (readelf + DW_AT_producer per unit); src/analyzer-glib.h
  (analyzer build only: GLib allocators declared to -fanalyzer; leak warnings off, GCC 15.2
  FP with g_autofree); tools/analysis.py = clang-tidy + cppcheck vs tools/analysis-baseline.txt
  (compared to origin/main's copy, which ./build writes; may only shrink; 10 permanent
  entries); tools/check-source.py rules (nodiscard on GError ** functions, unsequenced &x/x
  args, NULL GError with discarded result, no suppressions/(void) casts except VOID_CASTS,
  no paths in src logs, no ->message comparisons, no hidden chars), self-test first;
  stall watch (lifetime.c, GBK_STALL_MS=250 in tests; registration functions are macros
  passing #callback); clang-format (.clang-format, whitespace commit in
  .git-blame-ignore-revs); Dockerfile packages from snapshot.ubuntu.com (SNAPSHOT arg;
  move the date to take updates). The peer standard wants no CI; the user's rule wins.
- MY RECURRING SLIP: filtering build output (grep) hid failures/compile errors twice.
  Always: set -o pipefail; ./build X > out/build.log; echo exit; grep error: too.
  Third time (2026-10-16): a background `./build check > log; echo exit $?` always "exits
  0", I read the notification, not the echoed line, and pushed a commit whose tests failed
  (69eded6). Fix: run `./build check > log 2>&1` as the background command ITSELF, nothing
  after it, so the task's exit code is the check's.
- Not built yet (proposed 2026-10-11): New Folder/New File, rubber-band selection, drag and
  drop (ask user if they use it), remember window size, parallel statx.
- REMOTE BROWSING (2026-10-17): plan in docs/remote-plan.md, red-teamed, APPROVED by
  the user with the decisions in its section 11. Execute phase by phase, in order.
  Done: phase 0 (18aa15c), phase 1 GbkLoc (src/loc.{h,c}): every UI path is a GbkLoc; file
  code gets paths only via gbk_loc_as_local (remote -> NOT_SUPPORTED / EREMOTE, tested with
  gbk_loc_new_remote_for_test). check-source rule `locpath` limits gbk_loc_path() callers.
  Phase 2: src/proto.{h,c} (codec, fuzzed: fuzz-proto), src/serve.c = quoin-serve (poll
  loop, non-blocking stdio, scanner watches, info on threads, --shell-at HEX). serve_lib =
  the GTK-free part of core (filetype natsort entry inotify scanner fileops proto);
  check-binary.sh allowlists quoin-serve's NEEDED libs. Shipped in releases + install.sh
  next to quoin. Fuzzing found a real OOB read (type byte before length check) in 20 s.
  Phase 3: src/conn.{h,c} GbkConn (I/O thread, socketpair + MSG_NOSIGNAL, forced ssh
  options, push-install via `exec sh` script, magic/HELLO/build check, ping/dead timers),
  src/remote.{h,c} GbkRemote registry (one conn per host, PrepareForSleep closes all,
  NM StateChanged -> "network-up", idle close), lifetime gbk_dbus_signal (raw
  g_dbus_connection_signal_subscribe poisoned elsewhere). Tests: tests/fake-ssh (modes via
  a file), test-conn, test-remote (GTestDBus), test-sshd (real sshd as non-root +
  nss_wrapper; image has openssh-client/server, libnss-wrapper).
  Phase 4: GbkAddress (loc.h, scp rule) + gbk_browser_open_address (pending until the
  remote home is known); dirmodel remote source (gbk_remote_default set by GbkContext),
  GBK_DIR_DISCONNECTED (keeps entries, retry backoff 1..30 s, network-up, window
  focus-in, info bar Retry / Log in in a terminal); gbk_menu_works_remote = the one list of
  what works remotely (menu + shortcuts + drag/drop); pathbar host button; props via
  gbk_conn_info; F4 remote = TerminalRun ssh -t ... --shell-at HEX; Network ☰ submenu
  (~/.ssh/config Host names + used hosts). GtkMountOperation parent-ref leak worked around
  in window.c device_action (found because the registry made the leaked context visible).
  Phase 5: protocol LIST/LSTAT/READ(+CREDIT/CANCEL)/LISTING/STATED/DATA/END; serve.c
  general worker Tasks (credit cond var for READ); fileops GbkSource (local: fds +
  copy_file_range; remote in conn.c via worker-thread Calls routed by channel in the I/O
  thread, dead connection fails every Call); gbk_ops_run_from; GbkStatEntry lives in
  fileops.h; jobs COPY remote->local; clipboard x-special/quoin-locations (cliptext,
  fuzzed); fetch.c = Open/Open With remote files (cache, read-only, 7-day cleanup).
  Found: window teardown crash (two tabs, selection, first tab current) - fixed, tested.
  check-source `widening` rule after the 6th implicit-widening finding.
  Phase 6a: src/peer.{h,c} (serve_lib) = both directions: GbkOutbox (frames from any
  thread; replaced conn's out buffer and serve's done queue), GbkAsker (calls + a copy's
  source + gbk_asker_run_job), GbkAnswerer (LIST/LSTAT/READ/REMOVE/GET_INFO tasks in
  SESSIONS; laptop's is restricted: only its own sessions' roots, openat2
  RESOLVE_BENEATH|NO_SYMLINKS; tests/test-peer.c), GbkJobRunner (server runs JOBs with
  gbk_ops_run_from, QUESTION/ANSWER/PROGRESS/CREATED/DONE). Server channels have bit 63.
  Moves delete originals via GbkSourceOps.remove = REMOVE in a recording session:
  gbk_ops_remove_unchanged keeps anything not as FIRST listed. job.c plan_transfer picks
  here / read-from-there / run-there. Cut/Paste/Paste Into now work remotely; drops onto
  remote stay refused (phase 8) in ask_drop + view.
  Phase 7 (2026-11-01): remote rename/create/trash/delete/executable/permissions = JOB
  requests run there (GbkOpKind RENAME..PERMISSIONS, request .name/.rwx, proto v2);
  peer.c run_single dispatches; job.c plan_there/run_there. See remote-plan.md "As built
  in phase 7". menu: only EXECUTE*, ACTION still refused remote.
  Phase 6b (editing): see remote-plan.md "As built in phase 6 ... editing". New: GbkFileToken
  (fileops), GbkSourceOps.resolve/.state, gbk_ops_upload (+ hooks.upload_conflict, LAST
  field so positional hook initializers still work), GBK_OP_UPLOAD (jobs only), job kinds
  FETCH/UPLOAD, proto RESOLVE/RESOLVED/UPLOADED + END carries the state as read,
  edit-store.c (core: records/locks), edits.c (gui: watcher singleton, gbk_edits_init in
  main, gbk_edits_shutdown at exit; callbacks owned by a private E.owner object, since the
  GtkApplication may outlive the watcher in tests). Tests: test-fileops /upload, test-conn
  /edit-round-trip, test-remotewin /edit-upload /unsent-offered /cache-cleanup (stand-in app
  stays open while ~/hold-app exists; GBK_JOBUI_* answers are public for tests).
- STATUS FOR NETWORK WORK (user, 2026-10-18): the status bar is the place ("what is it
  doing"); NOT the path bar (it says "where am I"), NO tray icon. Desktop notifications
  (notify.c, org.freedesktop.Notifications, async, per-key replace) only while no Quoin
  window is active: saves low urgency 5 s, failures/questions stay. Status bar right side:
  w->activity label, same text in every window (gbk_edits_say). The X11 busy cursor the
  user saw while saving is not set by Quoin (no cursor code); suspected startup
  notification from launching the app (pending until the app reports ready, ~30 s).
- IN USE, not app running (user, 2026-10-18): edits.c surveys /proc on a thread (open
  files inside the copy's folder by link text; inotify watches on copy/folder via fdinfo).
  Test lessons: a forked child of the test process was invisible in /proc (the test process
  isn't dumpable), so tests watch with a separate python3 program; and a plain g_usleep in
  a GUI test stops Quoin's timer (surveys replace each other unread): use run_for().
- EXIT LEAK CHECK in main.c logs (g_critical), never aborts (user, 2026-10-18); tests keep
  their own fatal checks.
- STRAY DIALOGS (bug, user, 2026-10-18): a parentless dialog isn't an app window, so the
  process could exit under it; the exit lifetime check then aborted (core dump). Now every
  window that can be up with no file window joins the app (gbk_jobui_keep_app: progress
  windows, errors, the edits notice and unsent question); edits counts only GbkWindows for
  "last window closed"; the notice withdraws itself when nothing is open any more.
- ANALYZER + REFCOUNTS: -fanalyzer can't follow refcounts: a task/job referenced by a
  table AND its worker gets "use after free" on error paths. Give such things ONE owner
  (the worker) and let tables borrow them under a lock (peer.c tasks and jobs).
- SCRIPTED EDITS: Python str.replace replaces EVERY match (hit a second poll loop in
  conn.c, 2026-10-18; UBSan caught the OOB). Use a match-exactly-once helper (out/edit.py,
  `once(path, old, new)`: recreate it if out/ was cleaned) or the Edit tool.
- UI rule (user, 2026-10-18): an action says what it will do before you click it. The Open
  entry names the application ("Open With Mousepad") whenever one app will be used.
- appchoose.c: GtkAppChooserDialog for Open With ▸ Other Application… and for Open on files
  with no default app (replaces the "No application is set" error). Tick box = set default;
  otherwise set_as_last_used (joins recommended). Modal + destroy-with-parent: dies with its
  window. Tests pick via gbk_appchoose_set_pick_for_test (the list can't be clicked). GUI
  tests must not "activate" a selection holding files with no app: the modal chooser then
  swallows later Menu-key presses.
- CHAIN with && : a check run after a failing edit script tests unchanged code (did it
  2026-10-17). Edits then `./build format && ./build check`. RECURRED 2026-10-18 (the
  rule was written down and still skipped), so now Engineer: out/edit.py leaves
  out/EDIT-FAILED on a failed edit and ./build refuses to run while it exists.
  RECURRED 2026-11-01 via a bare `assert` in an ad-hoc edit script (not once()), so the
  guard didn't fire: use must(cond, what) from out/edit.py for any check in an edit script.
- FORMAT before CHECK: `./build format` rewrites C with clang-format; run it before every
  `./build check` (check refuses unformatted C; I tripped it twice in one session). Phase 0 there
  (fsync before deleting a moved source; reject "."/".." in entry validation) is a real
  defect fix independent of remote work.

## quoin --select (2026-12-10)
Asked for by the user via another Claude session ("Firefox Dolphin file manager handler"):
a shim ~/.local/bin/quoin-filemanager1 (D-Bus activated as org.freedesktop.FileManager1,
outside this repo, NOT ours to edit) answers ShowItems etc. by running quoin; it will pass
the items with --select. Syntax: `quoin --select PATH...` (paths relative to cwd, absolute,
or file:// URIs with no host / localhost / this host). selects.c (core, tested by
test-selects) groups by parent folder in order, drops repeats, "/" opens "/". main.c makes
one window per folder, gbk_window_select_names (window.c: shows hidden if any name starts
with '.', then gbk_browser_select_names). Pending selections no longer expire while the
folder is still LOADING (browser.c). view.c scroll_pending: scroll_to_index before the
view has a size, or before relayout has columns for the item (selection set in the same
model update), is done at the end of the next relayout. Was a real bug (selected but not
scrolled); /window/select catches it. A bare "-x" argument is now refused as an unknown
option (use ./-x). Native FileManager1 in Quoin: offered, not asked for.

## Paste content (2026-12-11)
User: pasting raw data (an image) asks a name and saves it; works over network folders;
a pasted URL is fetched and saved. Decisions (AskUserQuestion): fetch with curl in a
separate process; plain text is saved too ("Pasted text.txt"); URL name asked FIRST, from
the URL (gbk_clip_name_for_url, else "download").
- Flow: paste_into -> gbk_clipboard_get_files; none -> gbk_clipboard_get_content (TARGETS,
  gbk_clip_pick_target: image/png > other images > image/* > audio/video/pdf > text;
  text that is ONE http(s) URL (gbk_clip_url) -> URL) -> on_paste_content -> name_dialog
  NAME_SAVE ("Save Pasted", free_name numbers against the active tab) -> GBK_JOB_SAVE.
- GBK_JOB_SAVE (job.c): planned as a COPY of a staged file ~/.cache/quoin/paste/XXXXXX/<name>
  (0700); worker writes the bytes (O_EXCL) or gbk_download()s, then run_transfer: MOVE when
  here (no double write), COPY to another machine. Staging removed by the worker when done
  AND in shared_unref (never-started jobs). Conflicts asked as for any copy.
- download.c (serve_lib): curl -q --fail --location --max-redirs 10 --proto(-redir)
  =http,https --connect-timeout 30 --speed-limit 1 --speed-time 60 --globoff --output P
  --url U, via gbk_capture_ticking (capture.c: new tick callback ~200 ms, false cancels);
  progress = file size; no size limit; error = curl's last stderr line minus "curl: (N) ".
  curl added to the Dockerfile; tests/http-server.py (python3 -I) + tests/testhttp.h.
- Tests: test-clip /clip/pick,url,name-for-url; fuzz-clip; test-download; test-job
  /job/save-bytes,/job/download; test-remotewin /remotewin/save-there; test-window
  /window/paste-content.
- Not done: Quoin's own "Copy Full Path" text pastes as a text file containing the path.

## Standard controls from the C/GTK appendix (2026-12-13, user: adopt all three)
Asked by another Claude session for the coding standard; report back without project names.
- counted_by: GBK_COUNTED_BY(n) (prelude.h) on GbkEntry.data (data_len replaced key_len;
  gbk_entry_key_len() computes it; same struct size) and GbkGitPath.path (size, +4 bytes).
  Count set right after g_malloc, before any write (fortify would read garbage otherwise).
  Planted e->data[e->data_len]: UBSan "index 14 out of bounds for type 'char [*]'";
  WITHOUT the attribute nothing caught it, not even ASan (the byte falls in the struct's
  tail padding, still inside the allocation). cppcheck: unknown macros make it skip the
  header AND every file including it (old findings showed as FIXED): define every new
  attribute macro in tools/cppcheck-glib.cfg; the baseline gate caught it.
- UI-thread check: prelude.h defines role gbk_ui, GBK_UI (requires_capability), _GDK_EXTERN
  marking all GTK/GDK, gbk_ui_enter() (main.c), GBK_UI_TYPE_BEGIN/END around the 5
  G_DEFINE_*_TYPE of GTK subclasses: now GBK_UI_DEFINE_FINAL_TYPE[_WITH_CODE] in prelude.h, the one suppression (standard LN-8; check-source refuses it elsewhere). WITH_CODE expands GLib's _G_DEFINE_TYPE_EXTENDED_* itself: forwarding G_IMPLEMENT_INTERFACE splits on its commas.
  `#pragma clang attribute` does NOT support requires_capability: every function marked by
  hand (out/mark-ui.py loop on the compiler's errors: 294 definitions + 74 header
  prototypes in 13 files, plus the ACTION macro). ./build check step `uicheck`: CC=clang
  out/uicheck -Dui_check=true (-Wthread-safety), compiles quoin, quoin-serve,
  quoin-appimage only (tests not checked). meson probes: GTK in a worker, a GBK_UI helper in
  a worker refused; GTK after gbk_ui_enter allowed. check-source rule `uithread`: a
  g_thread_*/pthread_create function can't be GBK_UI; _GDK_EXTERN only in prelude.h.
  Planted in appicons.c worker: direct GTK call refused; g_autoptr(GtkWidget) and a call
  through a function pointer NOT caught (as the text says). No worker reached GTK: 0 real
  defects. Only GDK's headers use _GDK_EXTERN: include order of GLib etc. doesn't matter.
  Side effect: GTK as system headers let cppcheck parse tests/test-window.c for the first
  time (syntaxError baseline entry gone): 10 findings fixed, one real (mkdirs ignored
  failures). Also: GBK_STALL_MS 750 for sanitizer builds, 250 release (4th stall flake).
- Nullability: GBK_ASSUME_NONNULL_BEGIN/END (prelude.h) in 48 src headers (after their
  #includes); _Nullable/_Nonnull empty under GCC. All clang builds: -Wno-nullability-
  extension (-Wpedantic flags every _Nullable) and -Wno-nullability-completeness
  (assume_nonnull skips T ** : GError **, GLib autoptr macros: 5898 errors otherwise).
  ui_check build adds -Wnullable-to-nonnull-conversion; -Wnonnull is default. First count:
  6004 = 5898 completeness + 106 real (65 null returns, 41 null args); out/mark-null.py
  marked returns/params; 102 _Nullable in headers now. Compile check is flow-insensitive:
  guarded uses need GBK_CHECKED(x) (6), gbk_loc_remote_host (10), gbk_conn_ready_hello (4),
  gbk_dir_model_get_live (15); locals launder (only the analyzer sees through them).
  clang-analyzer-nullability.* (already in clang-analyzer-*) then raised 43; all resolved.
  REAL DEFECT: edit-store.c loaded records without gbk_host_valid; a damaged record's host
  made gbk_loc_new_remote return nullptr into gbk_job_new_upload (crash when offering
  unsent edits). Fixed at load; /remotewin/damaged-record. Latent: gbk_fetch_open_copy
  with a local loc (unreachable; now handled). meson probes: null / _Nullable argument
  refused, valid call allowed (the valid probe caught missing dependencies).
  Planted: literal null and _Nullable arg refused by clang; a laundered null caught only by
  the analyzer (NullablePassedToNonnull).

## Paste of big images broke after the first (2026-12-16, user bug report)
Symptom: first image paste fine; then "Nothing to paste", or a dialog only after spamming
Ctrl+V. Cause (reproduced with a bare GTK requester against a GTK owner, Xvfb): a clipboard
request made INSIDE the previous request's callback (our paste chain: locs, gnome, uris,
TARGETS, image) puts GTK 3.24.52/X11 out of step with the owner after a large (INCR)
transfer: the next large transfer returns -1, a 256 KiB chunk, or the rest of the last one
(even answers to other targets). Not time-based; a fresh requester process doesn't see it;
small images never. FIX: gbk_clipboard_request_named (lifetime.c) queues every request
(clip_waiting) for one idle source that asks them (a queue, not data handed to the source:
cppcheck takes that for a leak, and its GTK library overrides a <use> entry). (First tried a GtkInvisible per paste via gtk_selection_convert: worked only
because it too deferred to idle; a mutation sharing one invisible still passed -> wrong
theory, backed out.) Test /window/paste-large-again: tests/clip-owner.c (separate process,
3 MiB image/png), 4 pastes each saved whole; runs in a g_test subprocess with
detect_leaks=0 because GTK leaks 1 byte per INCR transfer (its own GtkClipboard path too)
in unsymbolized static functions (a module suppression would hide our leaks). Mutation
(ask straight away) fails it: "paste 2: not saved whole".

## Mistake: a whole-disk search ran the user's machine out of memory (2026-12-21)
I ran `find -L / -name NsCDE` while planning. -L from / follows links in circles and remembers
everything: 18 GB in 36 minutes, a cartouche test run lost, and the kernel's OOM killer ended it.
It had gone to the background and I moved on without it. The answer was in /usr/local/share/icons.
Rules: never search from /; never -L outside a small tree; name the folders; prefix any search
that could be long with `timeout 20`; and a command that moves to the background is still mine:
stop it once its answer isn't needed. (Administer. An Engineer control, a hook refusing such
searches as Galley's guard-wait does, was offered to the user.)

## Data loss in moves to another disk, fixed (2026-12-22, found red-teaming the Rust plan)
Two bugs, in every release up to 3e01c654a2bb; local moves across filesystems only (same disk =
rename; moves from another machine already had the check):
- Source changed after it was copied (still being written, or files added): deleted anyway.
- Replacing a file, copy FAILED, user chose Skip: copy_file returns true for "carry on", caller
  took it for "copied" and deleted the source. Also: a link replacing a file was never copied.
Fix: every local cross-disk move goes through move_by_copy (Ctx.copied records each item as
listed), deletes only via remove_all + gbk_listed_unchanged, shared with peer.c's REMOVE.
Inode number is NOT compared (FAT/exFAT renumber); ctime decides. Tests:
/fileops/move-keeps-what-changed, move-failed-replace-keeps-both. Both failed before the fix.
Lesson: a bool meaning "carry on" read as "it worked". In Rust: an enum (Done/Skipped/Stop).
Known, not fixed: bytes written between the last check and unlink, or later through an open
descriptor, are lost (no API closes that); copies onto NFS probably fail (RENAME_NOREPLACE).
Gate: fuzz targets run five at a time (was one by one), same time each; a planted crash failed it.
Mistake (2026-12-22): ran the gate as `./build release > log; echo "exit $?"; grep ...`, so the
background task reported 0 although the gate had FAILED, and pushed in the same command as the
check. Run it bare (`./build release > log 2>&1`, exit status its own) and push with
`[[ $(<out/release/released) == $(git rev-parse --short=12 HEAD) ]] && git push`.
The gate now runs its seconds-long checks (format, source rules) before anything slow.
Published with the data-loss fix: a01dd514d95b (2026-12-22). User decisions same day: no GTK
fallback, no new features in C, RTL much later (rust-plan.md).
Trial of PUI's view measured on the desktop (docs/view-trial.md). Harness: out/trial (probe.c, run.sh,
bulk.sh, sum.py; the view is paranoid-ui/crates/trial): tidy it into tools/ in R0. Build crates only
with that folder mounted. Screenshots: only the test's own window, never the root window.
Fixed after a01dd514d95b, NOT yet published: crash when git ends silently (capture.c).
R0 progress: container mounts /src read-only, only out/ writable (2026-12-22; in-container.sh refuses
to run otherwise; `./build format` alone gets a writable tree). So `./build shell` can't edit sources.
NEXT in R0: Rust toolchain + vendored/offline crates in the image, workspace + lints + canary, tests
that run the programs (appimage, fileops driver), gate scripts not tied to /src, harness into tools/.
tests/programs/appimage.py: black-box tests of $QUOIN_APPIMAGE (TAP, meson test program-appimage, ~23 s
debug), pass on C; the R1 Rust helper must pass them unchanged. Checked by planting bugs in copies
(out/plants.sh); a plant that doesn't build proves nothing, so look for BUILD FAILED.
Not covered there: the memory/CPU limits and the 64 MiB decompression cap. NEXT: file-operations driver.
tests/fileops-driver.c + tests/programs/fileops.py (program-fileops, 21 tests, ~2.4 s debug): file ops
from outside; the driver waits at each question/progress step, so tests change files mid-operation.
R2's Rust driver must speak the same lines. Planted bugs: out/plants2.py (19 planted, 16 caught).
NOT visible from outside, so R2 needs another control for each (strace test or a type that can't be
misused): RENAME_NOREPLACE on a move's rename; O_NOFOLLOW when delete opens a folder; fsync before
replacing a file. test-fileops.c stays until R5 (it also tests gbk_listed_unchanged directly).
RUST IS SET UP (2026-12-22), from the standard's starters/rust: root Cargo.toml, crates/formats (first:
appimage::image_offset), Dockerfile.rust (own image; packages vendored into it at build, no network),
tools/rust-gate. `./build rust` (gate, ~12 s warm), `./build prove [plant]` (25 planted bugs, 2 min),
`./build advisories`, `./build rust-shell`. check/release run the Rust gate first.
- Writes go to /src/.cache = out/rust. The gate reads what git TRACKS: `git add` new files first.
- New dependency: exact pin in root Cargo.toml, then Cargo.lock must be regenerated with the network, in a
  copy holding only manifests (done with `cargo generate-lockfile` in a cartouche-dev image, out/lock).
- New tests: `rust-checks test-floor --record --workspace`; new panics: `panic-sites --record`; both write
  to the tree, so run them on a copy or write the file by hand from the gate's message.
- prove-checks isn't in the gate, only --applies-only: run `./build prove` whenever the gate changes.
- `bash -n` misses a comment after a line-ending backslash; ShellCheck (in the Rust gate) doesn't.
Golden results are made module by module as each is ported (both versions exist until R5); for the
AppImage reader the comparison is both programs on the same files, fuzz corpus included.
R1 progress (2026-12-22): crates/squashfs, crates/formats (desktop, appstream, picture, appimage::read) and
crates/helper (bin quoin-appimage) done. Passes all of tests/programs/appimage.py, plus confined.py
(reads /proc while it is blocked on a full pipe). Order in main.rs: limits, open, seccomp lock, then
read. out/compare.py C RUST real|text|corpus compares the two programs: 8 real AppImages equal but
for resampling (mean 1-2 of 255) and FreeCAD's icon, which C can't show (glycin wants threads, RLIMIT_NPROC
0); 2,972 fuzz-corpus files equal; of 3,000 mangled .desktop/AppStream files 95 differ, all malformed.
11-26 ms against 60-176 ms a file.
- A panic needs SYS_gettid (its message names the thread): without it catch_unwind never got a chance.
- In Docker every process already has Seccomp: 2, so count Seccomp_filters (confined.py did the former
  first, and passed with the lock removed: found by planting that by hand).
- usvg's DEFAULT resolver opens files an SVG names; both resolvers are replaced (picture.rs).
- `./build advisories` also refuses packages under a week old (tools/package-ages, standard TC-4). When it
  does: `cargo update -p X --precise OLDER` in the out/lock copy.
SHIPPED FROM: out/rust/target/release (build: staged_release), checked by check-binary.sh ... rust; the
release build's C tests run against it (meson -Dported_programs), debug's against the C one. Releases
carry third-party-licences.txt (tools/licences). The C helper stays, unshipped, as the referee until R5.
FUZZING: `./build fuzz-rust [s]` (tools/rust-fuzz, fuzz/, its own Cargo.lock, image stage `fuzz` of
Dockerfile.rust); check/release run it 20 s a target. Four targets, no crash yet; a planted panic is caught.
Changing Cargo.lock means changing fuzz/Cargo.lock too (copy it there, then `cargo metadata`).
R1 IS DONE but for publishing (the user's word) and a long fuzz run.
PARANOID UI (2026-12-22): at 816aca8b726954d74126e2d7a05efc182088aa35 fallback fonts are read in parts, the idle
shm copy is dropped after 1 s, _NET_WM_PID set, menus + clipboard done. Measured again (docs/view-trial.md; out/trial/
run2.sh, bulk2.sh, sum2.py): memory now equals C's maximised, a third of it at 700x440; 100k names is R3's.
f2e34f106d6e PUBLISHED 2026-12-22 (git crash fix, Rust quoin-appimage). Its docs/windows.md reviewed, and
BUILT to the review at 3e8b0ca34f1e7107051d37c061b553bf73957659 (read, accepted; not built against yet): update(program,
from, message), follows/belongs_to/modal, on_closed exactly once, keep_alive() guard, moment() for the keyboard.
R4 no longer waits for the windows interface. Still to come there: selecting part of an entry, tabs, progress
and information bars, touchpad, desktop font, then drag and drop (design comes to us for review).
Losing X: edits are safe (copy + record on disk); run must return normally so our Drop cancels jobs.
R2 STARTED (2026-12-22): crates/base (errors = GLib's numbers, Details/Token/Listed, names; pure), crates/fs
(copy, moving, remove, trash, mounts, upload, single, source trait, place = Temp + rename_new), crates/fs-driver
(bin fileops-driver, never shipped; same lines as the C one + --plain-rename = as on NFS). NOT in fs yet: owner and
group NAMES and git status for Properties (gbk_ops_info has them): needed by peer's info answer.
Judges, for both versions: tests/programs/fileops.py (26), faults.py (strace: each system call failing with EIO
and killing in turn; also NOREPLACE, NOFOLLOW, fsync-before-replace from the log; ~18 s), same.py (C against Rust on
random trees, 20 s; SEED=n repeats one; release build's meson only, -Dported_programs). tests/golden/errors.txt.
Longer: FROM=n SECONDS_EACH=s same.py, four at once.
C BUGS found by the port, all fixed in C too, with tests: skipped copy remembered as first hard link (wrong contents,
silent); listing that fails half way taken as whole (copy lacks files, silent); files dated before 1970 or
after 2262 couldn't be copied. PUBLISHED 86d8eaa7621f (2026-12-22), installed.
Known differences, wanted: trash notes 0600 (GLib 0644); a file without a note in the trash is never replaced
(GLib does); NFS works (C: RENAME_NOREPLACE refused, copies probably fail; unfixed in C); C also names a failed
replacement in `created`.
Dockerfile's apt-get install lacked --snapshot, so the C image was never pinned: fixed.
PROTO DONE (2026-12-22): crates/proto, one enum Message with encode/decode, one frame format with C (version 4). Info,
Choice, Scan, Entry, Git* are in base. Judges: tests/programs/proto.py (golden file tests/golden/proto.txt from
the C, `--write`; random inputs against $PROTO_REFEREE; `--seeds DIR` for the fuzzers), proto-driver in C and Rust.
385,000 random inputs the same. A path or name too long to send is an Err in Rust, gbk_fatal in C.
The C fuzz target's JOB check was out of date (aborted at a valid upload), so fuzzing had never got there: fixed + seeds.
Meson: options may not start with rust_; a changed meson.options needs a fresh build dir (in-container.sh does it).
prove-checks looks for the FIRST failing step: a plant must be formatted and pass clippy to reach the tests.
SERVER DONE (2026-12-22): crates/programs (process groups, capture, run, user names WITHOUT NSS), crates/watch (hub,
folder, git), crates/peer (Outbox, Asker, Files, Jobs), crates/serve (bin quoin-serve). Ships STATIC, from
out/rust/target/x86_64-unknown-linux-gnu/release (tools/static-server); glibc's LGPL: docs/dependencies.md.
Judges: all C suites through QUOIN_SERVE (release build), tests/programs/serve.py (the window's end in Python; SERVE_REFEREE
compares with the C; ONLY_RUST=1 adds memory limits); fuzz target git. Not in peer yet, for R3: restricted
answerer, "via" a third machine, own sessions, run_job.
KERNEL: the server refuses Linux before 5.8 (crates/serve/src/kernel.rs; syncfs hid lost writes). Planned in R2 but
MISSED in bc0b7147c8b8, which was published without it: at each milestone's end, tick off the plan's [RT] items one by one.
`quoin-serve --version` says "Rust". File operations also run on ext4 (TMPDIR=/src/.cache/x): faults.py all pass; three of
fileops.py fail there in C too (relatime; trash on a bind mount). STILL NOT RUN on btrfs and FAT (needs mounting).
Stricter than C, wanted: malformed answers and protocol errors stop jobs cleanly first; lists wait when > 4 MiB is unsent.
Rust/C on 100k files (medians of 7): start 0.8/2.8 ms, watched 404/432 ms, memory 3.2/6.3 MiB, read 1190/1080 MB/s,
copy 960/930 MB/s. bc0b7147c8b8 PUBLISHED 2026-12-22, then ba9163f0c9fb (kernel check). R3 STARTED: crates/core first.
PARANOID UI 2026-12-22, commit "Tabs, progress, an information bar, touchpads, and the desktop's font": all that R4's first
usable version needs is there by its account (not read by us yet). TabBar (TabId never reused), Progress, Panel::notice,
fractional Wheel, desktop font followed (Options::font Option<FontChoice>, None = desktop; font_pixels gone),
ui.select(entry, byte range), text.generation() for kept widths. on_closed tested for nested modals.
TRIED on the user's desktop at aebeaa1b054ef461330f03c16e44ce578649de58 (2026-12-22; out/trial/ui3, recordings in
out/trial/live): touchpad smoother than GTK, no step counted twice, font right and followed. USER DECISION: scrolling by
another amount than GTK 3 Quoin is fine. Reported to them: sideways finger drift is added to Wheel and makes content step back;
lines 17 px where Pango has 18. Untested: a real mouse wheel, other dpi. Next from them: drag-and-drop design for review.
PARANOID UI at 85d798260e5e9b702cf0669d8a1a73ad7277b10e: sideways drift fixed (one way leads), lines 18 px, sizes are TextSize now. Not tried
by us. Its docs/drag.md reviewed 2026-12-22; asked for: on_end also after the window closed; an end for "dropped, never heard of
again" (keep the files if data was given). Next trial: ask the user whether a turn from down to sideways feels lossy.
crates/logic (the plan's `core`: that name hides Rust's own) = paths, sorting, types, config, views.ini, commands, --select,
clipboard text, items, menus. Referee: tests/programs/logic.py (both versions; golden/logic.txt from C with --write). Known,
wanted differences: a leading "//" is tidied, brackets in a web address must hold an IPv6 one, a config with bytes that aren't
UTF-8 (even in a comment), a blank before [Group] and keys for a language. Not in it yet: moving gbk-file.conf, XDG folders, reading files (client's).
crates/view = Folder (rows, generation handles, order) + FileView (layout, selection, keys, mouse, search; owns the
Folder; `layout` due while is_stale, and nothing can be clicked till then). Rows are made (type, sort key) on the watcher's
thread. Measured with out/trial/speed (run.sh builds; toolkit at 6f712cc in ui/) against out/release/tests/bench-scan, 100k files,
C/Rust: listing 350/260 ms, re-sort 63/38, toggle hidden 81/26, bytes per file 153/135, new file seen 11.2/10.6 ms; the window's
thread busy 65-105 ms in all. Toolkit canvas 1200x800: frame 1.7 ms (worst 5), first layout 22-34 ms, new file to drawn 10 ms.
crates/client = Machines (one Connection per host, ends itself when unused) > Connection > sessions, watching, share;
Job (all tasks, here or there), LiveFolder (retry 1 s doubling to 30 s), Edits + record.rs (same .ini files as C) + usage.rs
(/proc). fs::Reach/Root = what another machine may open here (openat2). Tests: crates/serve/tests/client/ (end to end, in one
binary; Desk and Machine in common.rs; fake-ssh). Differs from C: install script has no gzip or checksum (ssh guards it; a test
cuts the script at ~200 places); sleep is also seen by boottime - monotonic, whatever D-Bus says; what is
edited is judged on one thread; an unwatchable copy is always made read-only; Edits::drop waits for its thread.
NOT PORTED on purpose: moving the pre-rename gbk-file.conf (the C version has done it on the only machine there is).
FLOCK: unlock explicitly. Closing isn't enough while another thread starts a program (it has our files until exec).
./build takes out/.lock: a second one refuses. Before trusting a finished task, check that it is the one meant: a "failed" job of
mine once went on to its own gate, beside the next one (2026-12-22).
Better than C on purpose: a click between a change and the next layout hits nothing; a double click opens only what the first
click was on. Pending selection is FileView::select_names.
crates/dbus = our own small client (blocking calls, signals by a function; 4 MiB a message; fuzzed; tested on a real dbus-daemon).
Own because the libraries bring an async runtime and tens of packages for five calls. gdbus emit --address never says Hello: use --session.
crates/desktop = Folders (XDG), Applications (default/recommended/choose), IconTheme (PNG), settings (config, types, views.ini),
Devices, Notifier, SystemWatch (sleep, network up; R4 wires them to Machines::close_all and LiveFolder::retry), Labels (AppImages).
APPLICATION RULES are GLib's, from gdesktopappinfo.c 2.88 (out/ref/glib): order = all config folders, then all data folders;
mimeinfo.cache is one more "added" list of its folder; a type's other names are resolved in every list; desktop-specific lists and
defaults.list may only have defaults; an id in an earlier data folder masks what later folders say of it; Hidden apps aren't
recommended, but can still be the default; a broken .desktop falls through to the next folder's. Checked: 997 types of the user's
machine and 1,500 made-up desktops, no difference from gio (tests/applications.rs, ROUNDS).
DEVICES go through gvfs's volume service (org.gtk.vfs.UDisks2VolumeMonitor and the others in /usr/share/gvfs/remote-volume-monitors),
what GTK itself asked: it decides what is shown and names it (snap's loop devices are hidden), tells of an unmount before it
happens, asks for passwords by signal (MountOpAskPassword; answer in base64 with a NUL), and covers phones. The plan said UDisks2
directly: that would have meant gvfs's rules a second time. Phones are mounted with `gio mount <address>` and found by ListMounts.
NOT TRIED on real hardware: stick, encrypted stick, phone (R4, with the user).
Own readers are waited for (2 s) by /proc/self/fd, not by asking each scanner.
Labels keep the helper's answer whole in ~/.cache/quoin/labels/<hash of path> (C: shared thumbnails + .ini). The shared thumbnail
cache comes with R6, for pictures and AppImages alike. Notifications go over D-Bus, not notify-send.
client::Starter = opening, running, actions, terminals; an app with Terminal=true gets the user's TerminalRun.
crates/details = Properties as data (Section, Field, Value; Permissions). fs::WallTime = local times.
R3 DONE, gate passed (d2301d037a36). Next: R4 with Paranoid UI; R0's leftovers below.
DECIDED (user, 2026-12-22): crates/dbus becomes a repository of its own, paranoid-dbus, once Jackstay starts its move to Paranoid UI;
not before. Jackstay's tray needs two things it lacks: answering calls (it ignores them) and owning a name (~100-200 lines, a guess).
FOR R4, from the toolkit (2701b44, not yet read or tried by us): launch tokens, one for each application started (App must learn
StartupNotify; client::Starter has one environment for all launches, which has to change); set_tip/set_tab_tip; Label::shortened.
It has NO ACCESSIBILITY interface: user told 2026-12-22, no answer yet; goes on the list of differences for approval.
Drag and drop is in 6f712cc66ec13467833c81949aadb187c5250d96 (pushed; to be read by us; try with Firefox when the user allows a run). OUR RULE stays: copies whose uri-list was given to a program are never deleted by the
drag, however it ends (src/dnd.c; many programs copy after saying finished).
R0 left: measurement harness into tools/. The parity checklist and the differences for the user to accept: docs/parity.md.

## R4, the window: crates/app (from 2026-12-22)
FIRST PART (browsing) written: bin `quoin-next` beside the C `quoin` until R5. Modules: files (toolkit View around view::FileView),
window (widgets, status), quoin (App: all messages), menu, icons (own thread; the folder's thread prepares the first chunk's),
shortcuts (one table, asked by view and window), status, history, look (git colours). Tests: crates/app/tests/window.rs drives the
real Program without a display, real folders and threads; `QUOIN_PICTURES=dir` keeps what is drawn as PPM.
SECOND PART (tabs, path, jobs) written 2026-12-22: window (FileWindow has Tabs; history, live folder, visit and message are a tab's; order
and hidden files the window's), path_bar (own View; folds into "…"), jobs (progress window after 500 ms or at a question; questions),
naming (rename, create, save pasted, delete), pasting, words (texts of jobs), underway (all jobs; main's, not Quoin's), sorry (window after a panic).
THIRD PART: properties (reads on a thread of its own, peer::info for files here; again after each job of its window; asked = nth reading)
and choosing (Open With > Other…, and what nothing opens: the current default first, recommended ones bold, then all).
As in GIO, an application chosen ONCE for a type that had none opens it from then on: it is the only one associated.
FOURTH PART: drives (menu, password and choice windows; trait Drives stands between Quoin and desktop::Devices so that tests need no bus;
a question closed by anybody is answered with Cancel in cancel_unanswered), Trouble in window.rs (the line "Can't reach…"),
main::watch_services (300 ms after the start: devices, sleep closes connections, a network retries them).
FIFTH PART: editing.rs (files of other machines: fetched, opened, watched by client::Edits; `Work` in jobs.rs names a job or an upload, both have
the same windows; KeepAlive while anything is watched; activity text in the status line of every window; the mark is a drawn pencil plate + bold).
SIXTH PART: dragging.rs (out: PLACES + uri-list + text; files of other machines are fetched only when a program asks, "quiet" job without windows:
a window opening under the pointer would become the drop target; copies given and dropped are watched (is_drop), all others deleted;
in: always the menu Move/Copy/Cancel; path bar takes drops too; edge scrolling by a 40 ms timer that ends at the end).
Tests reach a "machine" via tests/fake-ssh, in mode "hang" until Desk::answer; quoin-serve is taken from beside the test binaries.
The test's application must STAY OPEN (note.stays) or the watcher rightly sees it end and stops watching: that was a flaky test once.
Firefox (the user, 2026-12-23: links and files dragged in did nothing): a LINK comes as text/plain + text/x-moz-url, never uri-list; a PICTURE
has its http address in uri-list; only a finished download is a file:// uri. Now taken as pasting takes them (name asked, then curl). C never took them.
Real Firefox runs in the quoin-build container on Xvfb with /snap/firefox/current mounted read-only: out/ff/go.sh (hook.sh = what to do).
All parts of the window are there now. Firefox drag and drop on the real desktop, both ways: the user says all fine (2026-12-23, 3195fa9).
Also tried by the user on 2026-12-23, all fine: USB stick (mount, open, copy, unmount), editing over ssh ("Saved…"), scrolling in both views.
NOT tried on real hardware, and can't be: encrypted stick (the user has none), phone (its USB port is broken). Say so at the switch.
RE-MEASURED on the user's desktop 2026-12-23 (3195fa9; canvas freed at rest; machine busy, load 5-8, so all times are higher than on the 22nd), medians C/Rust:
names, 1000 files 567/262 ms; wheel step 52/4.2 ms, maximised 49/14; frames in the burst, maximised 23/149 (of 250);
own memory 1000 files 9.5/3.2 MB, maximised 9.7/3.2; 100k 27.5/21.3, maximised the same. While in use and 1 s after, a maximised window has 7-8 MB more.
Rust is ahead in all of these, NOT in CPU: a step of the burst, maximised, 5.3/6.8 ms (it shows some 6 times the frames). At the usual window size
C hardly drew during the burst in 2 of 3 runs (0 and 1 frames), so its frames and CPU there say nothing. One maximised reading of nine was 10.2 MB;
probably drawn within the last second, not checked.
The user on that (2026-12-23): the extra CPU is insignificant for so many more frames. All differences in docs/parity.md accepted; no screen reader; MIT.
The place button is ✎ (U+270E): the user wanted an icon and suggested ✍ (U+270D), which is hard to make out at 10 pt. Costs no memory (out/pen).
ENCRYPTED IMAGE in place of a stick: tried by the user 2026-12-23, passed (opened, file changed in it). out/crypt/stick.img (LUKS1 by qemu-img,
password quoin-test), attached with `udisksctl loop-setup -f`; detached again.
R4 IS DONE but for the gate of the last change. Next: R5 (independent review, newer toolkit, tables, the switch on the user's yes).
Toolkit f3130ac: a window at rest (1 s) frees its canvas; insert_tab. VmSize then looks large (36 MiB reserved): judge by RssAnon.
A JOB SENDS NOTHING until its machine has answered (Worker::reach): queued work would still be done there after Cancel. The C version
queues it, and Cancel waits until ssh gives up: known, not fixed there (it goes with R5).
Shortcuts come as Message::Shortcut and are ignored while a place is typed; Message::Do is from buttons and menus.
CRASH TRIAL (out/crash.sh, panic put into main by hand): the copy under way was finished whole, Sorry was shown, exit 1. Xvfb needs -noreset for it.
Icon theme: the desktop's setting (Program::desktop), followed live; without a settings daemon GTK's settings.ini (IconTheme::chosen).
MEASURING: tools/window-bench/run.sh in `./build shell` (own Xvfb, no window manager, so "max" = normal there).
2026-12-22, private display, medians C/Rust: names visible, 1000 files 191/56 ms; own memory 11.9/6.4 MB (1000), 30/25 MB (100k);
a wheel step answered in 12/1.3 ms; CPU a step 5.5/1.0 ms. 2026-12-22, USER'S DESKTOP (out/trial/desk.sh, desk.txt), medians C/Rust: names, 1000 files 371/152 ms (Rust had 2 of 10 near 400);
wheel step at 700x440 21/3.6 ms, maximised 45/14 ms; frames in the burst, maximised, 53/237, late 52/0; CPU a step 6.0/2.9, maximised 6.7/6.9 ms;
own memory 1000 files 9.6/4.2 MB, 100k 27.5/23.1; MAXIMISED 9.6/10.6 (WORSE) and 100k 27.5/23.4-29.6. The difference is the size of the
toolkit's canvas, kept at 4 bytes a pixel (1920x1015 = 7.8 MB). Shown to the user, as the plan asks.
The toolkit's session can't be read from this one (trusted devices only): ask, then watch its commits (out/ref/paranoid-ui, git fetch).
Toolkit at 1ab575b (2026-12-22, diffs read; its docs/panics.md reviews every panic, fonts contained): on_menu, set_icon, icon_theme, selectable labels, letters. Path bar: fold into "…" (its advice).
A PANIC in update goes through `run`: main catches it, Underway::leave_alone (what asks a question is cancelled), Sorry, then waits for the jobs.
No Drop of Quoin may stop a copy.

## R5, before the switch (from 2026-12-23)
Independent review of file operations, remote access and helpers: findings in out/r5/findings.md (untracked until all are fixed).
FIXED in C and Rust (both had them; comparing the two could not show them):
- git status ran programs that the repository's own settings name (filters, submodules' filters, a partial clone's lazy fetch). Now
  the repository's filters are overridden with the user's own or nothing (watch/src/git/filters.rs; defused_filters in git.c).
- Replace with a link that leads to the replaced file destroyed the file. Refused.
- The hard-link memory of a copy could point to a file that was replaced since. Checked before linking.
- "Your copy stays here" was deleted after 7 days. Now `Declined` in the edit record, never deleted by age.
Only in Rust: rename/move onto another name of the same file says so; copy into itself through a bind mount; permanent delete
stays on one disk; no setuid when the owner couldn't be kept; an upload cut off by a lost connection is tried again.
./build: `x=$(staged_release)` went on after a failed gate (bash drops -e in $(...)). inherit_errexit, `|| exit 1` on the gate's own line, lock while
staging. NEVER `x=$(f) || exit 1`: left of || errexit is off inside f whatever the option (SC2310 holds it in ./build).
Second batch: the server narrows a job's session to its own files; floods, windows and name counts are limited; the same machine
under two names is recognised; a cancelled fetch leaves nothing; script words in .desktop Exec are quoted. A hung mount and tcsh
can't be tried here.
TOOLKIT 4841b946 (its CI green): emoji in colour, file dialogs, hovering, line breaks, fonts remembered in ~/.cache/paranoid-ui/fonts.
Codecs 076f786, the same commit for both. It draws unseen characters as nothing, so base::with_unseen shows them by number wherever a
NAME is shown (to_name for bytes). to_shown stays for what isn't a name or is edited: naming.rs starts from to_shown, and an
unchanged field renames nothing.
APPIMAGE ICONS were found by crates/desktop but never shown by crates/app until 2026-12-23: parity.md had counted the parts. Now
apps.rs. QUOIN_APPIMAGE or the quoin-appimage beside the program. A row of the parity table must name a test of the WINDOW.
INSTALLER: install.sh takes what the release's SHA256SUMS lists, of names it knows; all beside its place first, then renamed, quoin
last. tools/install-test (from ./build, before install and publish; in the C image, no network) does it from a stand-in for GitHub:
over nothing, over others and back, damaged releases, full disk. With older releases: out/r5/rel/* as more arguments (all passed,
172ead322394 to ba9163f0c9fb and a Rust one). The switch: a new file name must first be known to install.sh on main.
DRAFT with a new Cargo.lock: `docker build --target gate -t quoin-rust:draft` of the draft, then `bash out/draftrun.sh <<<...`.
D-Bus: header fields must have the type the specification says (fuzzing found a path sent as a text; seed path-as-text).
A test that starts a helper program waits until that is ready (hold_watch in test-remotewin.c); forced with a slow start.
Disk: out/rust/plants/full (10 GB) and target-draft (6 GB) are caches of mine, to be deleted when the disk is full.
12ca6dbb3924 PUBLISHED 2026-12-23 (C window with the review's fixes; installer by SHA256SUMS). The user tries quoin-next; the switch
(R5 step 4) waits for their word. Their installed Quoin was still 86d8eaa7621f at that time.
AFTER THE USER'S TRIAL of quoin-next: move the toolkit's pin from 4841b94 to b4edb1a99834aea938ab401195d141f55377e9dd or newer (its CI
green; read the changes first). Brings kerning, and paranoid_ui::PathBar<V, M> (the user decided for it), to replace
crates/app/src/path_bar.rs but for crumbs(): show(labels and values, current), on_choose, on_menu, takes(judge, take), own "…" menus,
so PathDid::More goes. Also font cache files by version, and none that names the characters shown (4841b94 writes one).
MOVED (from 2026-12-24) from the user's laptop to a headless server (which: `agora read quoin`; no machine names in this public repo). Build caches and out/ref (clones) weren't meant to
come along: images and caches build themselves at the first ./build; clone out/ref/* again when needed. Scripts in out/ name
/home/gbk/Projects/gbk-file. The user's desktop, and so the trial of quoin-next and any measuring on a real screen, stays on
the laptop: copy a trial build there, don't expect a display here. gh has to be logged in to publish.
THE SERVER BUILDS (2026-12-24): the full release gate passed there for e4b992097216, 25 min with the images built from nothing. No ssh key there, so
its checkout's origin is https (gh's login). Toolkit 4841b94..b4edb1a: path bar, view, menu and font cache changes read, nothing in them breaks
Quoin (it measures whole names, so kerning is fine). STILL TO READ before the pin moves: kerning itself (crates/text), hotkeys, file dialogs.
AGORA (2026-12-26): enrolled as quoin; this file, rust-migration.md and toolkit-needs.md are shared there. Its commit guard is a git hook, so it is
not installed (house rule: no hooks); run `agora guard check` before a commit that touches the notes.
JACKSTAY has released its move to Paranoid UI, so the condition for making crates/dbus its own repository (above) is met: ask the user when.
TOOLKIT 1e4f7161 (2026-12-26; its CI green), codecs 25079f9 for both. Diffs read but for what Quoin doesn't use: films, the shuttle, file
dialogs, and in the codecs SVG, WebP, fonts and JPEG. PathBar is the toolkit's now (path_bar.rs = crumbs() and the messages).
HELD KEYS: the toolkit ignores a repeated Enter, Escape and Space in dialogs, but leaves views to us: Files ignores a repeated Enter
(Context::is_repeat). Tested, and proved by taking it out. Ctrl+V held on still pastes again and again, as in C: not decided.
TRIAL BUILDS: `./build trial` = the release gate, then quoin-next, quoin-serve and quoin-appimage in ONE file (tools/trial-bundle, trial-head.sh,
trial-test), given to share-build of ~/Projects/fetch-builds (Galley's session owns that project; it has a README). The desktops
fetch it within five minutes. It unpacks into ~/.local/share/quoin-next/BUILD, so it never meets the installed Quoin's helpers.
The user agreed to this in place of `quoin-next` in a folder of its own. Nothing goes there without the full gate.
Ubuntu 26.04's readlink (uutils) stops at the first file that it can't read: use `find -printf %l` on /proc.
Tests of crates/app need the WHOLE workspace built: with `-p app` an older quoin-serve is beside them, and everything on "ws" waits in vain.
TOOLKIT fde25dd3 and paranoid-dbus db629363 (2026-12-26, the user's yes): crates/dbus is GONE, `dbus` in the manifests is paranoid-dbus. One commit
of it for Quoin and the toolkit, as with the codecs; fuzz/Cargo.toml must have the very line of Cargo.toml (rust-structure).
STRANGERS' SIGNALS: any program may send a signal straight to another, whatever that asked for. So every Rule names its sender, and
paranoid-dbus holds it against who sent it. Before, a program of the session could put a text of its own in the password window of a drive, or close
the connections by a false PrepareForSleep. Tests a_stranger_is_not_heard, a_strangers_sleep_is_not_heard; plants strangers_*.
The C Quoin subscribes by GIO with a sender for sleep; its drives go through GIO itself. Not looked at further, as C goes.
The plant endless_message went with the crate: message sizes are paranoid-dbus's to test.
`staged_release` asks the C Quoin for its version in the image: a machine without GTK can't run it. First trial build shared: e7bf759.
A NEW PLANT must pass every gate step before the one that is to catch it (no unused variable, formatted, no new panic site). Before `./build prove`,
which takes minutes, apply it to a copy, mount that over /src in the rust image, and run fmt, clippy, panic-sites and the tests at once.
TRIAL 2 shared: 786e1b3 (2026-12-26). `./build trial` works from start to end. The user's trial and then their yes come before R5.
TRIAL FINDINGS (user, 2026-12-26): 1. padding: DONE, margin and spacing 4 in file windows (window.rs), dialogs keep the toolkit's. 2. the menu and pencil
buttons need real icons, not letters (the pencil is a box in fonts without it); options asked. 3. the status line is squeezed by git's and
the activity's text, 300 px each, and a git summary that is cut can't be read anywhere, as its tip says something else; options asked.
ICONS (user, 2026-12-26; since 7791079 they are the toolkit's, see below): our own, made so that they can be given to the toolkit: symbols.rs has nothing but the toolkit's types, and a character for each
pixel, as the toolkit's own eye. Not offered to the toolkit yet: after the user has seen them. Its Color hides its parts, so the ink is three numbers.
The path bar's home icon needs an icon beside a label in the toolkit's PathBar: not asked for yet.
STATUS LINE (user, 2026-12-26): a view of ours, status_line.rs. A click shows all of it, the next goes back. The room is shared so that no part is squeezed out;
what is cut is in its tip. "Opened" and "Dropped" go after 10 s (mention), all else stays (announce).
CLOSED BEFORE IT WAS SEEN (trial, 2026-12-26): a viewer closed within the 5 s between two looks at the processes counted as "never seen", so Quoin went on for
10 minutes after its last window, with the notice. Now what was started is followed: if its process, its group and its name are all gone at two looks, the copy
ends with the last window. With a window open it stays, as does one whose program can't be known by name (sh, flatpak...). The C version has the same fault: left,
as it goes with the switch. A copy that is opened again starts over (open_again).
SAME-GIT is random: it found that Rust said "record" where C says "record type". Fixed in Rust, pinned in watch::status. A failure there names its SEED: replay it.
TRIAL 3 (19be9b2), the user, 2026-12-27: icons perfect, the open status line good, the viewer bug gone. One line of status moved by some pixels on a click:
now centred when open too, tested pixel by pixel. The icons are offered to the toolkit.
## Preparing the switch (from 2026-12-27; the switch itself waits for the user's yes)
GIT GOLDEN: tests/golden/git.txt, 306 answers of the C quoin-serve, written with `serve.py --write` (SERVE_REFEREE = the C one), asked by golden-git.
crates/watch/tests/status.rs had named that file since R2, and it wasn't there. It catches the "record type" difference by itself.
The program tests need no Meson: tools/program-tests is a step of the Rust gate.
SPEED: crates/fs-driver/src/bin/speed.rs, a step of the Rust gate (8 s): 100k files listed, sorted, laid out, scrolled, followed. Processor time, best of 5.
On the build computer, idle / beside another build: listing 430/600 ms, 184/194 bytes a file, sorting twice 55/85 ms, hidden files on and off 36/53, layout 19/28,
a step of scrolling 19/41 us, a new file seen 11.6/12.1 ms. Limits about 3 times the idle ones. All tests pass with changes seen 150 ms late (plant changes_seen_late).
It doesn't draw: frames are the toolkit's. tools/window-bench measures a real window by hand.
REAL SSH: crates/serve/tests/client/sshd.rs, sshd on 127.0.0.1. Only test-sshd.c had it, and a misspelt option of ssh got past all else.
Every other C test has its like in Rust (looked through by name, 2026-12-27).
STILL TO DO: a mutation run with the misses read (cargo-mutants 27.1.0 in an image of its own, about 5000 mutants; fs, peer, client first); a rehearsal.
COMPACT BUTTONS for the status row (20 px, not 27): the toolkit's session puts it to its owner. The user (2026-12-27): with edges, strongly; flat buttons
are bad ("flat design was a mistake" is the motto of the Classic theme). Told to the toolkit's session.
BEFORE A COMMIT that adds a crate, a program or a step: `./build rust`, all of it. Its steps done by hand once left out the test floor.
TOOLKIT 7791079 (2026-12-27; codecs and dbus as before): Button and Toggle .compact() for the status row, 19 px. It has our two icons as Icon::Menu (the
same pixels) and Icon::Edit (smooth edges). The user chose theirs (2026-12-27: "more visually appealing"), so symbols.rs is gone. PathBar::icons (Icon::Home) is there too: the user
had chosen names only (parity.md). Read but for what Quoin doesn't use: tables, trees, split panes, lists of choices, film.
sshd.rs has ssh start its server through a pipe (ProxyCommand): with a port, tests beside each other took it from one another.
REHEARSED (2026-12-27): install-test with the Rust quoin 266283097e9b as the release: over 12ca6dbb3924, ba9163f0c9fb, bc0b7147c8b8, 86d8eaa7621f,
172ead322394, and back to each: ok. The helper still had its old name there; quoin-inspect was only a stand-in. Still to rehearse: deleting the C.
MUTANTS: 22 "caught" ones were caught only by the ssh tests' port race, so that run was thrown away. The image has to have the tree's dependencies.
SWITCH REHEARSED WHOLE (2026-12-27, in a clone, nothing published): out/switch.sh (untracked) does it all from a clean tree: deletes the C, renames to
quoin and quoin-inspect, one Dockerfile and one gate (tools/gate). `./build release` passed there without any C; trial-test ok; install-test over
12ca6dbb3924 and ba9163f0c9fb and back ok (needs the C image: the old quoin wants GTK, so run it before the C image goes). It moves what only the C
gate had: hardening of quoin and quoin-inspect, desktop-file-validate, install-test, trial-test; and the licence notices now cover quoin itself.
Left for the day itself: README.md, CLAUDE.md, install.sh's text, docs that name the C; run ./build format; then the full gate.
MOUNT TEST NEVER RAN (found 2026-12-27): fileops.py what-is-mounted wanted `unshare`, which the container forbids, printed "not checked" and passed. Quoin
was right all along. Now compose.yaml mounts the disks (/disks, tests/programs/fstab) and the test FAILS without them; other disks' trash is tested there
too. Running fileops.py by hand needs those mounts: use the `rust` service. Don't write tests that pass over themselves.
MUTANTS, RESULT (2026-12-27): client+peer 681 planted, fs 548; no bug of Quoin's found, but gaps in the tests, now closed where a miss could hurt.
Left on purpose: in fs 60, of which the only one that could lose anything is copy.rs `settle` -> Ok (needs a real network drive; the rule for which
drives need it is tested); the rest are `|` for `^` with distinct bits (the same), depth limits off by one, names that differ in case only on FAT.
In peer+client: timing, exact size limits, clean-up after a crash. The peer+client ones left were read, not each proven harmless.
C KEEPS SETUID (found 2026-12-27 by a new test): copying e.g. /usr/bin/su with the C version leaves a copy that is the user's and setuid. The Rust one drops it,
as cp does. Not fixed in C, which goes at the switch; the last C release has it. For the release notes. The gate's C half runs fileops.py too:
run `./build check`, not only `./build rust`, after changing tests/programs.
R5 IS DONE (2026-12-27): published cfbf79e2a733, the first Rust release, installed from GitHub into an empty folder and compared. Its notes were written by
hand (gh release edit). Never tried on real hardware: encrypted stick, phone, network drive, sleep with a remote folder open. NEXT: R6 (thumbnails, picture
properties), after the user has lived with it; re-read the standard first. Reviewed Galley's Chase plan the same day (views of one application inside
another): sent, nothing built, the user decides.
CHASE, state of 2026-12-28: the contract is docs/forme.md in paranoid-ui (read twice for Quoin; all points taken). The widget for the host is on its
main: `crates/chase`, example host `crates/gallery/src/bin/host.rs`; the widget itself is not reviewed or tried here. Finding installed formes is on
main at 7f085780d9d0cf7bbabc6db9b4cd162ef8d98a4a (read before that at 8a857c7f, no objection). Show the texts of `refused` where the user sees them,
not only in a log: an ordinary desktop can fail the rule (another account in the user's own group), and they say what to do. Images from the
network come later (the user, 2026-12-28): `Told::WantImage` is answered with `None`. Quoin's part (a tab that shows a file) waits for the user's word. To put to the user then: a link
to a file opens a folder or what has a forme, and only selects anything else, so that a link starts no program.
TABS BETWEEN WINDOWS (2026-12-30; the user's wish): crates/app/src/tab_moves.rs, crates/logic/src/moved_tab.rs. Each launch is a process of its own, so a tab goes as
text over X drag and drop, the same way within one process. Only our own format is offered, and its number is in its name: another version of the text needs another number, or
an older Quoin takes a tab that it can't read. The tab goes away here only when its bytes were asked for after the drop. The window that it came from takes it too, and knows it
by `mark`. Selection and scroll position stay behind. A window of one tab has no bar, so that tab can't be dragged (told to the user).
TOOLKIT 69ec038 (2026-12-30), codecs f985168, dbus as before: read whole for drag, tabs, x11's drag and display, and the codecs that Quoin links; the rest since 7791079 by its log.
New for us: DragEnd::Nowhere, Program::drag_ended with a moment. skrifa and 15 packages with it are gone.
TRIED WITH A MOUSE (2026-12-30): two processes under Xvfb and xfwm4, xdotool: into the other window's body and bar, Escape, own bar, own body, desktop. All as meant. A new window
keeps to where the window manager puts it, not to the pointer.
PUBLISHED c940186cdc1c (2026-12-30) with the tabs; the user tried them on a real desktop the same day: as expected.
EMBEDDING (the user, 2027-01-01): the read-only rule of Chase goes, and a host implements no support code; the toolkit comes first, for Foresheet, Galley, Cartouche, Mainsheet,
Capstan and later ones. Proposal to Paranoid UI: docs/embedding.md. An editor's tab dropped on its own application's window becomes a tab there (proposed, the user didn't object).
Proposed and not answered yet: "Open in Tab" in the menu and Ctrl+Enter, double-click as today. Quoin's own part (tabs that hold a file) waits for the contract.
THE CONTRACT is Paranoid UI's docs/embedding.md (draft, c3a38d0, 2027-01-01); reviewed for Quoin, 13 points sent. Decided by the user the same day: local files first; Galley is embedded
whole, a host knows one kind and checks no lock. Galley gets its entry only when its page is in a forme of its own. Open for the user: whether Quoin shows that an application reads
files in the open. For Quoin later: our tab format must hold the ticket (new number in its name), a tab with a view goes only at `Moved`, views on a device close before it is unmounted,
"Open in Tab" only for local files. Nothing is built on names before the toolkit's step 2 is pushed.
TESTS UNDER LOAD (2027-01-01): three tests of crates/app/tests/window.rs failed in about 1 run of 10 on a busy machine, all by races of their own. Quoin sends a copy once
two looks find it the same: a second apart in use, 20 ms in the tests, where half of a slow write counted as saved. Tests save whole files now (written beside, renamed). Before: 6 of
63 runs failed; after: 0 of 63. A wait in vain says what the windows showed.
EMBEDDING, state of 2027-01-02, on the toolkit's 8d1d5b9005dee1a20a1d7cf84166195872d55ea9. crates/app/src/documents.rs: a document lies over its tab's folder, which back and up show
again, with the file selected. Ctrl+Enter, or "Open in New Tab". WHICH APPLICATION: `AllInstalled` is read anew for each menu and each opening, as the .desktop files are; for the nearest
kind of the file (`Applications::kinds`: a C source is a text/plain, so an entry needs to name only that), and of several the desktop's usual one. An entry that doesn't count is named in
the status line. CLOSING: all ways go through `Quoin::close_documents`, which asks by `Program::close_embeds` (a tab, going to a folder, a whole window also by its button, a device before it
is let go: all of them or none); the application asks its user in its own dialog. One that hangs isn't asked: dropping its view gives what is unsaved a window of the application's own.
After "Save As" the tab is about the new file. Keys do nothing to hidden files: `document_command` names every command. The row above a view in trouble is the toolkit's.
Tried under Xvfb with Foresheet c99b3d4 through an entry: editing, its question (save, keep, discard; tab and window), Ctrl+O (a tab beside it), Save As, frozen, ended, opened again.
IN TESTS the stand-in program greets as the toolkit's line begins: who never does isn't asked before it is closed. An `EmbedNews::Ended` of our own ends nothing; `Desk::let_go` does.
DRAGGING such a tab (crates/app/src/tab_moves.rs): the text carries the file, the application's ID and the toolkit's ticket, made only after the drop. NEVER take a program from that text:
any program can drop one; the receiver looks the id up among what is installed. The old tab goes at `EmbedNews::Moved` and not before; `Ended` while `Document::is_coming` takes the new one
away again, and the file is never opened instead (it would be open twice, once without what is unsaved). Dropped nowhere: `Program::move_embed` into a new window.
To do there: a tab dropped on a window of the application itself, and the reverse. Foresheet installs its entry since f880fb7. Types go by
the end of the name, so README or Makefile can't be opened in a tab: a question for the user once this is in use.
THE STANDARD has moved on since c3acb42 (to dfc7fb194f22, 2026-12-31: 130 commits, mostly on decoders and measuring, and new versions of panic-sites and prove-checks). Skimmed only; to be
read whole and adopted in a pass of its own. Look first at: `sync_all` before a written file is dropped, and locks released by `unlock` (Rust appendix).
TESTS ON A DISK IN MEMORY (2027-01-01): the gate's Rust tests have TMPDIR=/disks/memory. A move ends with `syncfs`, which flushes the whole host disk, other projects' builds too: a test of a
move to and from a machine failed by that after 10 s, and takes a steady 0.8 s now. The speed step stays on the real disk. Git then said its reason in the line before the last:
Quoin now tells the "fatal:" line.
PLANTS: three in one evening stopped at the formatter or clippy, each found only after a full run. The standard's newer prove-checks has a quick run that tells this at once: adopt that first.
Until then plant it in a copy, and run `cargo fmt --check`, clippy and the one test there (2 minutes), before `./build prove`.
