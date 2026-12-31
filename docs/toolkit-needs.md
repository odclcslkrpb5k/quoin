# What Quoin needs from Paranoid UI

For the Paranoid UI session, from the C source on 2026-12-22. The plan itself is
[rust-plan.md](rust-plan.md). Where this and the C disagree, the C is right: say so and I'll fix this.

## 1. Steps, and what each needs

| Step | Needs from the toolkit |
|---|---|
| R0 foundation, **trial of the view** | `475326f` as it is |
| R1 `quoin-appimage`, R2 `quoin-serve` | nothing |
| R3 everything behind the window | nothing; `view` is drawn on the off-screen canvas |
| R4a one window to browse in | the view, menus, clipboard |
| R4b several windows | `run`/`App`/`Proxy` settled, dialogs, a program that outlives its windows |
| **R4c first usable version** | tabs, path bar, status line, progress, information bar, Properties' widgets |
| R4d the rest | drag and drop, launch tokens |
| **R5 the switch** | everything below marked *switch* |

No window code is ported before the interface for several windows is settled.

## 2. Features, by the step they block
- **Trial:** nothing more.
- **First usable version (R4a to R4c), in this order:** menus with check items and submenus;
  clipboard; several windows; dialogs (section 3); a program that outlives its windows; tabs; toggle
  buttons, a one-line entry, labels shortened in the middle; progress bar; information bar with
  buttons; touchpad scrolling; the desktop's font and size.
- **Switch:** drag and drop both ways; launch tokens; startup notification; tooltips; selectable text;
  reordering and scrolling tabs; the text field menu; underlined letters (mnemonics) in dialogs.
- **After it:** tabs that go to another process (there since 69ec038). **Not needed:** dead keys, other alphabets.

## 3. Windows and dialogs
"Follows" means it closes with its file window. Default is the button Enter presses.

| Window | Contents | Buttons (default in bold) | Relation |
|---|---|---|---|
| File window | toolbar, tabs (shown when more than one), path bar, view, status line, information bar | | outlived by jobs |
| Properties | rows of name and selectable value, shortened in the middle with the whole value as a tooltip; a 3×3 grid of check boxes, with headings; a selectable octal value; a note; "Reading…" or an error first. Rebuilt when the details arrive. Later: tabs, thumbnails | Close, Apply | follows; not modal; several at once |
| Progress | title, bar, current file shortened in the middle | Cancel | **outlives the file window**; shown after 500 ms, or at once if it must ask; closing it cancels, and it goes when the job has ended |
| Name exists | text, "Apply to all" check box | Cancel, **Skip**, Keep Both, Replace or Merge | over Progress |
| Error in a job | text | Cancel, **Skip** | over Progress |
| Can't be trashed | text | Cancel, **Skip**, Delete Permanently | over Progress |
| Upload conflict | text | Don't Upload, **Keep Both**, Replace | over Progress |
| Failure | title and text | Close | keeps the program running |
| Delete permanently? | text | **Cancel**, Delete | modal, follows |
| Rename, Create File, Create Folder, Save Pasted | one entry, 30 to 60 characters wide, Enter accepts; all selected, or only the part before the extension | Cancel, **Rename / Create / Save** | modal, follows |
| Open With | heading; a list of applications with icons, recommended ones first, a way to show all; "Always use it for this type" check box | Cancel, Select | modal, follows |
| Still uploading | text with a list | OK | no parent: shown when the last window has closed |
| Edits never uploaded | text with a list | Discard, Show, **Upload** | keeps the program running |
| Drive password | today the desktop's or GTK's own: password entry, how long to remember it | Cancel, Connect | follows. Quoin will need to draw it |
| Drive is busy | today GTK's own: the programs using it | Cancel, Unmount Anyway | follows |

There is no "connect to server" window: `host:folder` is typed in the path bar, and `ssh` asks in a
terminal. The path bar is a row of toggle buttons that turns into an entry.
**Menus:** application menu, context menus, sort order, open edits, and the drop menu. Items can be
greyed out, checked, and show their shortcut.

## 4. Drag and drop
**Offered when dragging out,** in this order:
1. `x-special/quoin-locations`: Quoin to Quoin, for folders on other machines too.
2. `text/uri-list`: only if the files are here or can be fetched. For files on another machine they are
   downloaded during the drag, so the data can be **late, or never come** (then an empty answer).
3. Text formats: paths, or `host:/path`.

**Accepted:** the first two, on the view (a folder under the pointer, otherwise the folder shown) and
on the path bar's buttons.

**Actions:**
- Offered: copy, move, link, ask.
- Accepted: ask if offered, otherwise copy, otherwise move. The status is "no" over a dragged item
  itself, or its own folder.
- **Quoin always asks:** a menu at the pointer after the drop: Move Here, Copy Here, Cancel.
- The transfer is finished as soon as the data arrives, before the menu, and **never asks the source to
  delete** anything. Quoin never deletes because a target asked it to.

**Feel:** the drag starts past the desktop's threshold; pressing a selected item keeps the selection
until release; near an edge the view scrolls every 40 ms.
**Programs:** GTK 3 and 4, Qt, Firefox and Chromium. Between Quoins, and with a second GTK 3 program
driven by real X input, is all the C version has been tested with; the user hasn't given a list.

## 5. Windows, jobs and processes
- **Each launch is its own process,** on purpose: a crash can't take other windows with it. A second
  launch never reaches the first, so there is no connection to own. Ctrl+N makes a second window in
  the same process, and `--select` can open several at once.
- **The process lives while any of these does:** a file window; a running job; an open question or
  failure message; an edited remote file still being watched. The last may have **no window at all**
  for hours, then show one ("Still uploading", an upload conflict).
- So windows must be made from a worker's message, with no parent and no user event behind them.
- If a file window closes, its jobs go on, and their windows lose their parent without closing.
- Properties and modal dialogs close with their file window. Their late answers are dropped.

## 6. Memory
Counted per process, in fresh windows, after first paint and 5 s idle:
**private + swapped (`smaps_rollup`) + memory shared with X (memfd) + what the X server grew by.**
At 700×440 and at 1920×1080, with and without one Chinese file name.
**The limit is the C version measured the same way on the same day;** no fixed figure yet. For scale,
C windows in long use have 8 to 14 MB private, plus up to 4 MB swapped, without the X server's part.

## 7. The numbers to compare with
Not measured yet: they need the user's desktop, and windows will flash. C and the view's trial will be
taken in one sitting, taking turns, 20 of each:
- **Start:** from `exec` to the first frame with names in it.
- **Scrolling:** 100,000 names, scripted wheel input through XTest: from input to the frame, and frames
  missed.
- **Memory:** as above.

"Worse" is a median worse by more than 5%, or by more than C against itself varies.
