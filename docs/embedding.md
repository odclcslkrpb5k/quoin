# Whole applications in another's window: a proposal for Chase

From Quoin, 2027-01-01, for Paranoid UI, which owns the contract ([forme.md](https://github.com/odclcslkrpb5k/paranoid-ui/blob/main/docs/forme.md)).
Nothing here is built or tried. "Decided" is the user's word; all else is a proposal, to be corrected by whoever knows better.

**Answered the same day** by Paranoid UI, Galley, Cartouche and Capstan. The contract is written in Paranoid UI's repository and counts where it differs. Quoin agrees to these corrections:
- **Only local files are embedded at first.** If the host died, the user would save to a copy that nobody uploads any more, and lose work.
- What belongs to the window with the focus (keys, clipboard, drags, input methods, popups) goes through the host's toolkit; dialogs are real windows of the application.
- Closing has two steps: ask all views, then close all or none.
- A hand-over makes a new view of the same document and removes the old one after the new one's first picture. An application of one process for each window may answer a drop on its own window
  with a new window.
- "One document has one place" is the application's choice, and needed only where it edits.
- Contract and bytes must be usable without the toolkit, as Cartouche has its own window code.
- A film says ahead when its pictures are due. Films come after the first version.
- Back and forward go to the view first, like other keys; what it has no use for is the host's.

## Decided (the user, 2027-01-01)
- **The read-only rule goes.** Embedding is only useful if what is embedded can do real work.
- **The host implements no support code** for what it shows. Having to would defeat the purpose.
- The toolkit is improved for this first. **It is for all our applications,** and those to come: Foresheet, Galley, Cartouche, Mainsheet, Capstan.
- The first use: Foresheet in a tab of Quoin. Such a tab can be dragged to another window of Quoin, or out to a new one. What a window of Foresheet does with one
  was the user's question; the answer proposed is below.

## The idea
**An embedded view is one more window of its application, which happens to be drawn in a host's.** The application owns the document: it opens, saves, watches and recovers it
with the code that it has. The host owns the frame: where it is, whether it is seen, and when the user wants it gone.

| | Today (version 1) | Proposed |
|---|---|---|
| The file | the host reads it and sends bytes | the host names its place; the application opens it |
| Saving, recovery, git, neighbours, network | no, or asked of the host | the application's, as in its own window |
| Process | a new one for each file | the application's choice: one for all its windows (Foresheet), or one for each file |
| Who may speak | only the host | both, see below |
| The lock | the host demands it | the application's affair, as in its own window |

## What the toolkit would do, so that nobody else has to
1. **For the application:** `Program` takes a line to a host and gives a window for it, with a `WindowId` like any other. Widgets, messages, menus, tips, dialogs, clipboard, drag and drop,
   input methods and the keyboard work there unchanged. What can't work is told by one question ("am I embedded?"), not found out by failure.
2. **For the host:** one widget. It is given an application and a place, and tells: title, status, unsaved or not, wants to close, has ended. Nothing in it is particular to one application.
3. **All traffic between the two** is in the toolkit's crates on both sides.

**The test of this:** a new application becomes embeddable with its entry file and a few lines, and a host needs no new release for it.

## What the contract needs beyond version 1
- **Starting.** The host starts the program of the entry and gives it the line. That program serves it itself, or passes the line on to the one that is running already, and ends. The host sees
  no difference, so it has one way for both. The life of the view then hangs on the line, not on a parent process.
- **The application can speak first:** a save has ended, the file was changed, a film has its next picture. One way that keeps version 1's best property (one request at a time, nothing late):
  it may only say "ask me", and the host then asks.
- **More than one surface:** menus, drop-down lists, completions and dialogs reach beyond the room. They are the application's own, drawn by it. "Save as" and passwords are dialogs like others.
- **Paste, primary selection, drags both ways, input methods.**
- **Unsaved,** as a fact that the host can show; and **"may you close?"**: the application asks its user, in its own words, and answers yes or no. The host waits, without blocking anything else. The same when the
  host's window closes, with several views at once.
- **Hidden** is not "stopped": sound goes on and saves finish, but nothing is drawn.
- **Opening something else:** the application asks the host to follow a link to a file or folder; the host may decline, and the application then does what it does alone.
- **Keys:** the toolkit has one short list that is always the host's (tabs, closing, windows, Alt with Left and Right, Ctrl+L). All others go to the view first. Alt+Up leaves that list: in Foresheet it goes to the change before.
- **Time for films:** when a picture is to be shown, and when it was.

## Handing a view over
The document stays in the application. What is dragged is a **ticket**: the application's id and a random number that it gave out for this view. Whoever gets it asks the application for the view.

| A tab with a view, dropped on | |
|---|---|
| another window of the host, or another host | the view moves there |
| a window of its own application | it becomes an ordinary tab or window there |
| its own window, or Escape | it stays |
| anything else | a new window of the host |

- **And the other way:** a tab of the application dropped on a host becomes an embedded view.
- Text, undo, carets, unsaved changes and recovery are untouched, as nothing is read or written for it (Eliminate).
- **The new place has the view before the old one lets go.** If anything fails between, it stays where it was.
- A ticket is used once. One that the application doesn't know does nothing.
- The application can also take the view to a window of its own: for full screen, or "open in its own window".

## When something ends
| | |
|---|---|
| The application | The host lives, shows that it ended, and offers to open the file again. Recovery is the application's |
| It hangs | The host lives, says so, and lets the user close the view or wait. **It never kills by itself a process that may have unsaved work,** or that has other windows |
| The host | The line closes without a goodbye. What is unsaved gets a window of the application's own; the rest closes |
| The file is open in the application already | One document has one place: that one is brought forward |

## What is given up, and what stays
- **Given up:** the promise that a hostile file in a view can reach nothing. An embedded application can do what it can do in its own window. So each goes on keeping its dangerous parsing in
  confined helpers, or locks its page in as Galley's does; the contract should leave room for both.
- **Stays:** a view can't crash or hang its host, and the host checks every number that it is told.
- **A view starts only when the user opens a file,** never for passing over one.

## What each application is thought to need
| | Beyond a page that is shown |
|---|---|
| Foresheet | editing, input methods, paste, unsaved, the handing over |
| Galley | edit mode, links, neighbours; its page may stay locked in |
| Cartouche | the next and the previous picture (a list and its order, from whom?), smooth zoom |
| Mainsheet | passwords, large files read here and there, finding, printing |
| Capstan | sound while hidden, pictures on time, several layers, full screen |

## How it is judged
- Typing in a view costs at most 2 ms more than in a window of its own (version 1 measured 1.5 to 2).
- An application's tests of its window pass in an embedded one too.
- Tried by the gate, with two hosts and an application as real processes: every row of both tables above, and each side killed in the middle of each step of a hand-over.

## Questions for Paranoid UI
1. Does version 1 stay beside this, or become a case of it? Few use it yet, and two contracts cost more than one.
2. Is a view as a `WindowId` of `Program` right, or does something in the toolkit stand against it?
3. Files of other machines: Quoin gives the application its local copy and saves back what changes, as it does today. Is a name to show beside the place enough for that?
