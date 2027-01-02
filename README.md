# Quoin
<img src="data/icons/io.github.odclcslkrpb5k.Quoin.svg" width="96" alt="" align="right">

A small, fast file manager for Linux desktops (X11), modelled on
[Thunar](https://docs.xfce.org/xfce/thunar/start)'s compact view. It is written in Rust, on
[Paranoid UI](https://github.com/odclcslkrpb5k/paranoid-ui), for one person's daily use. The goals are to start instantly, stay instant in huge folders,
use little memory, and never crash.

A *quoin* is a wedge: in a ship's hold it keeps the cargo from shifting, and in a printer's
forme it locks the type in place. (Formerly gbk-file; the installer replaces an old install.)

Until December 2026 Quoin was written in C, on GTK 3. That version is in this repository's
history (`09f72a39d3d3` is the last commit that has it), and its last release can still be
[installed](#going-back-to-the-c-version).

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/odclcslkrpb5k/quoin/main/install.sh | bash
```

This installs the latest release into `~/.local`. It needs no root and copies five files:

- `~/.local/bin/quoin`
- `~/.local/bin/quoin-serve` (sent to other machines you browse)
- `~/.local/bin/quoin-inspect` (reads AppImages' icons and names, in a process of its own)
- `~/.local/share/applications/quoin.desktop`
- `~/.local/share/icons/hicolor/scalable/apps/io.github.odclcslkrpb5k.Quoin.svg`

Run the same command again to update. To make Quoin open folders by default:

```sh
xdg-mime default quoin.desktop inode/directory
```

The installer takes these options, set as environment variables before `bash`. For
example, `curl … | QUOIN_VERSION=<hash> bash`.

| Variable | Effect |
| --- | --- |
| `QUOIN_VERSION=<hash>` | Install a specific release instead of the latest. |
| `QUOIN_PREFIX=<dir>` | Install under `<dir>` instead of `~/.local`. |
| `QUOIN_ANY_OS=1` | Skip the Ubuntu 26.04 check (see below). |

To uninstall, run `rm ~/.local/bin/quoin ~/.local/bin/quoin-serve ~/.local/bin/quoin-inspect ~/.local/share/applications/quoin.desktop ~/.local/share/icons/hicolor/scalable/apps/io.github.odclcslkrpb5k.Quoin.svg`. If Quoin was there before December 2026, `~/.local/bin/quoin-appimage` can go too.

**Supported systems.** Release binaries are built on **Ubuntu 26.04, x86_64**, and need
nothing but that release's C library. The installer refuses other systems rather than leave you a
program that won't start. On anything else, [build from source](#building). The machines you
browse over ssh can run **any x86_64 Linux from 5.8 on** (2020): quoin-serve brings the rest.

### Going back to the C version

Any release can be installed over any other:

```sh
curl -fsSL https://raw.githubusercontent.com/odclcslkrpb5k/quoin/main/install.sh | QUOIN_VERSION=12ca6dbb3924 bash
```

Your configuration stays as it is. That release needs GTK 3, which Ubuntu's desktops have.

## What it does

- **Two views, chosen per folder:** **Compact** (the default: small icons and names in
  columns that scroll sideways, like Thunar's compact view) and **Icons** (big icons with
  their names below, at most two lines, in rows that scroll down: for a folder of
  applications, say). Switch with Ctrl+1 (Icons) and Ctrl+3 (Compact), or from the ☰
  menu; each folder remembers its own. In the Icons view, **AppImages** show their own icon
  and their name and version ("FreeCAD 1.1.3") instead of the long file name. These are
  read in the background by a small helper program, `quoin-inspect`, that never runs the
  AppImage and can't harm Quoin if a file is broken or hostile; until it answers, and if
  it can't, you see the usual icon and the file name. Both are kept in
  `~/.cache/quoin/labels/`. Sort by name,
  date modified or size, always with folders first.
- **Show a file in its folder:** `quoin --select PATH...` opens a window on each path's
  folder with it selected and scrolled into view; paths in the same folder share a window.
  It takes `file://` URIs too. A hidden file turns on showing hidden files in that window.
- **Live updates:** the view follows changes on disk as they happen; there is no polling
  and no refresh button.
- **Big folders:** a folder of 100,000 files is listed in about half a second and uses
  about 190 bytes for each. The release gate measures both.
- **No thumbnails.** File types are decided by extension alone, so the program never reads
  a file's contents just to show the folder.
- **Tabs.** Each tab has its own path bar. Right-click a path bar button for that folder's
  menu.
- **Files in a tab.** An application made for it can show a file in a tab of Quoin and work there as in its own
  window. Ctrl+Enter, or **Open in New Tab** in the right-click menu. Going back shows the folder again; if something
  isn't saved, the application asks first. Files of other machines open in windows, as before. Applications say that
  they can do this with a small file that their installers write
  ([how](https://github.com/odclcslkrpb5k/paranoid-ui/blob/main/docs/embedding.md)).
- **Drag and drop.** Drag files out to any application, which decides what to do with
  them. Dropping files *into* Quoin (onto a folder, empty space or a path bar button)
  always asks first: **Move Here**, **Copy Here** or **Cancel**, at the pointer. Nothing is
  moved by accident. This works between Quoin windows on any machines too (see below).
- **Paste anything:** with no files on the clipboard, Ctrl+V saves what is there as a new
  file, after asking its name: a picture ("Pasted image.png"), other media, or text
  ("Pasted text.txt"). A copied web address (http or https) is downloaded instead, named
  after its file. Downloads run `curl` in a process of its own, with progress and Cancel;
  nothing is left behind if one fails. This works in folders on other machines too, and an
  existing name is asked about as for any paste.
- **Copies are like `cp -a`:** permissions, ownership (where allowed), timestamps,
  extended attributes and ACLs, hard links within the copy, and special files are kept.
- **Create files and folders** from the right-click menu on empty space.
- **Devices** in the ☰ menu: File System (/), then USB sticks, other partitions, phones
  and the like. Open one (mounting it first if needed, with a password prompt if the
  system asks), unmount it, or eject it. Before a device is unmounted, tabs showing it move off it, so Quoin itself
  never keeps it busy. Uses gvfs where installed, as Thunar does.
- **Other machines, over ssh, without mounting anything.** Type `ws1:` (that machine's
  home), `ws1:/srv/music` or `ws1:notes` in the location bar (Ctrl+L), run
  `quoin ws1:/srv`, or pick a machine from **Network** in the ☰ menu (the hosts in your
  `~/.ssh/config`). Folders there list and update live, as here. A laptop going to sleep
  or changing networks never freezes anything: the folder keeps its last listing while
  Quoin reconnects by itself. The first visit sends a small helper program, quoin-serve,
  to `~/.cache/quoin/serve/` on that machine; nothing needs installing there. Logins use
  your ssh keys and agent; when ssh needs a passphrase or a host key accepted, **Log in
  in a terminal** does it once. You can look around, see Properties, open a terminal
  there (F4), copy a path (`ws1:/srv/x`, as scp takes it), **copy or move** files
  and folders either way, within that machine, or between two other machines (`ws1:` to
  `ws2:`, passing through this one, which stores nothing on the way) with Copy or Cut,
  then Paste, and rename, create, trash (into that machine's trash), delete and change
  permissions there, as here. **Your right-click actions** work there if you give them a
  `RemoteCommand` (see [Configuration](#configuration)): it runs on that machine, in that
  folder, with a progress window whose Cancel stops it there; if it fails you see the end
  of what it printed. Execute stays for files on this machine. A move deletes
  an original only once the copy is safely stored, and only if it hasn't changed since.
  **Open** a file there and it is fetched into `~/.cache/quoin/remote/` and opened from
  there; each save is uploaded back, but only over the file as it was when you opened it
  (if someone changed it meanwhile, you choose: Replace, Keep Both, or Don't Upload).
  The status bar says what is happening ("Saving notes.txt to ws1…", "Saved notes.txt to
  ws1 at 14:02"); while Quoin isn't the window in use, a desktop notification says it too
  (briefly for a save, until dismissed for a failure or a question). Quoin keeps running
  after its last window closes while a file is still open in an app, and says so (it can
  tell when an editor closes the file, even if the editor keeps running). Files being
  edited show in bold, with a small pencil, in their folder, and **Files Being Edited** in the ☰ menu
  lists them. A save it couldn't upload is offered the next time Quoin starts. **Drag and
  drop** works with folders there as here: between them and this machine, either way,
  and between Quoin windows. Drag files from there to another application (a browser's
  upload, an editor, the desktop) and it gets copies downloaded here, into
  `~/.cache/quoin/remote/`; the download starts when that application asks for the files. A dropped file
  is like one you opened: save it in that application and the save goes back to `ws1`
  (with the same checks), for as long as the application keeps the file open. If nothing
  holds on to it (a browser's upload, a drop on the desktop), that ends by itself after
  a few seconds, sending back any change first. A file you already have open is dragged
  as that same copy. This is for files up to 64 MB in all; folders, and anything bigger,
  go to other applications as their `ws1:/path` text only.
- **Git status, at a glance.** In a folder inside a git work tree, names are shown in
  bold on a colour: **pale blue** untracked, **light green** new and staged, **yellow**
  changes staged, **orange** changes not yet staged (even if some are), **red** a merge
  conflict. Ignored files are in *italics*. A folder takes the most pressing colour of
  anything inside it, so changes deep in a tree show from the top. The status bar shows
  the branch and a short status (`main ↑1 · 2 modified · 1 staged · 3 untracked`), and
  the selected item's state; Properties shows a file's state, the branch and the last
  commit that changed it. It follows git as you use it, in a terminal or anywhere else
  (commits, `git add`, checkouts, fetches) with no refresh. Quoin only *reads* status, by
  running the `git` program in the background: a slow repository never holds up the
  folder. For safety it does this only in repositories you own on that machine's own
  disks (not network shares, FUSE mounts or removable media), with git's fsmonitor
  turned off, since a repository's own settings can make `git status` run commands.
  Folders on other machines (`ws1:`) show their git status too: git runs there, through
  quoin-serve, and only the results travel. That machine needs git installed; without
  it, nothing is shown.
- **Properties** (right-click menu or Alt+Enter): dates (modified, accessed, changed,
  created), size, owner, group, link target, and read / write / execute permissions you can
  change with Apply. For files, the right-click menu also has an **Executable** check
  item that switches execute permission on or off in one click.
- **Copy, cut, paste, trash, delete and rename.** File operations run in the background,
  with a progress window and Skip / Replace / Keep Both choices on conflicts. The clipboard
  works with other file managers.
- **Running files:**
  - Executable scripts run in a terminal that stays open, so you see their output.
  - Other executables run directly.
  - Everything else opens in its default application. A file with none asks which
    application to use, and can make the choice the default.
  - The right-click menu also offers Execute, Execute in Terminal and Open With, whose
    **Other Application…** opens the same list.
- **Your own right-click actions** per file type, such as "Extract Here" for archives
  (see [Configuration](#configuration)), with an optional `RemoteCommand` for files on
  other machines.
- **Status bar:** folder and file counts, the selection's size and free space on the left.
  On the right are the sort button (click to cycle) and the `.*` hidden-files toggle. A text
  too long for one line is shortened: click it to see all of it.

### Keyboard

| Key | Action |
| --- | --- |
| Arrows, Page Up/Down, Home/End | Move; with Shift, extend the selection; with Ctrl, move without selecting |
| Space | Toggle selection of the item under the cursor |
| Ctrl+A | Select all |
| Typing | Jump to the first name starting with what you typed |
| Enter | Open |
| Alt+Left / Alt+Right / Alt+Up | Back / forward / parent folder |
| Alt+H | Your home folder on this computer |
| Alt+Home | Home folder of the machine you are looking at |
| Mouse back / forward buttons | Back / forward |
| Ctrl+H | Show or hide hidden files |
| Ctrl+1 / Ctrl+3 | Icons view / Compact view, for this folder |
| Ctrl+L | Type a location |
| F4 | Open a terminal here |
| Ctrl+C / Ctrl+X / Ctrl+V | Copy / cut / paste |
| Delete | Move to trash |
| Shift+Delete | Delete permanently (asks first) |
| F2 | Rename |
| Alt+Enter | Properties (of the selected item, or the folder) |
| Menu key, Shift+F10 | Right-click menu |
| Ctrl+T / Ctrl+W | New tab / close tab |
| Ctrl+Enter | Open what is selected in new tabs: folders, and files that an application can show there |
| Drag a tab | Along its bar: another order. To another Quoin window: it moves there. Anywhere else: a window of its own. A file that is open in it goes along, with what is unsaved |
| Ctrl+Shift+T | Reopen the last closed tab (where it was, with its history) |
| Ctrl+Page Up / Ctrl+Page Down | Previous / next tab |
| Ctrl+N / Ctrl+Q | New window / close window |

While you type in the location bar, keys go only to the text. Delete and Ctrl+V edit the
path there; they never act on your files.

## Configuration

The config file is `~/.config/quoin/quoin.conf`, in INI style. Every setting is
optional. [`docs/example.conf`](docs/example.conf) documents them all, and the test suite
loads it, so it always matches what the program accepts. You can set:

- the terminal commands (F4, and running scripts);
- whether hidden files are shown at startup;
- whether the title bar shows the folder's full path or only its name (also in the ☰
  menu);
- the starting sort;
- the Icons view's icon size, and folders that start in the Icons view;
- script interpreters;
- extra extension → file type mappings;
- right-click actions.

The file is read strictly. One unknown key or bad value rejects the whole file, and
Quoin then reports every problem and uses the defaults, so a typo can't half-apply.

## Building

Everything builds inside a pinned Docker image (`Dockerfile`, `compose.yaml`), so the only
host requirements are Docker with Compose, and bash. Nothing is fetched during a build, and
versions are git hashes.

```sh
./build check       # every check, then fuzzing for 20 s a target
./build prove       # plant each bug in tools/plants.txt, and see its check refuse it
./build fuzz 60     # fuzz the readers of strangers' files, 60 s each
./build advisories  # known vulnerabilities in the packages used (needs the network)
./build format      # rewrite the sources with rustfmt
./build release     # check on a clean tree, marking the programs releasable
./build install     # install the release build into ~/.local (runs release if needed)
./build publish     # upload the release build as a GitHub release (maintainer)
```

`release`, `install` and `publish` refuse to run with uncommitted changes, so a version
hash always names exact source.

The build environment is Ubuntu 26.04 with a pinned Rust toolchain. Every package that Quoin
uses is pinned too, and [docs/dependencies.md](docs/dependencies.md) says why each is
acceptable. The code follows the [Paranoid](https://github.com/odclcslkrpb5k/paranoid-typescript)
standard. How it came from C to Rust, and what that taught:
[docs/rust-migration.md](docs/rust-migration.md).

### How it avoids crashing

These are checks the build enforces, not guidelines:

- Quoin's own code has no `unsafe`: the compiler refuses it. So do its two toolkits, for
  the window and for D-Bus.
- What can end a Rust program (`unwrap`, indexing, unchecked arithmetic) is refused too, and every
  place in the finished programs that could still panic is listed in
  [docs/panic-sites.txt](docs/panic-sites.txt). A new one fails the build until it has been looked at.
- Everything that touches a disk or the network happens on other threads, so a hung mount can't
  freeze the window.
- File operations never overwrite in place: they write a temporary file, make it durable and
  rename it over the target. Creating and renaming refuse to replace existing files.
  Deleting never follows links, and never reaches into another disk that is mounted inside.
  The tests make every system call of these operations fail once, and see that nothing is lost.
- What strangers wrote (AppImages) is read by a program of its own, which by then can only read
  that one file and write its answer.
- The readers of strangers' files, git's output and the network protocol are fuzzed.
- A check that can't fail is worth nothing, so `./build prove` breaks the code on purpose, once for
  each check, and sees that check object.

## Licence

[MIT](LICENSE).
