# From C to Rust: findings

A record of what this migration teaches, kept for the
[Paranoid standard](https://github.com/odclcslkrpb5k/paranoid-typescript), which had nothing on moving
a codebase between languages when it was started (`e7bbe77`, 2026-12-22). Entries follow the
standard's proposal form. Status: **open** (needs evidence), **ready**, **sent**, **landed** or
**declined**.

## 1. The old program's tests judge the new one only where they run it
- **Rule:** new. SHOULD. Engineer.
- **Claim:** port the parts that are already separate programs first, but count which old tests really
  cross the process boundary before relying on them. A test linked to the old code passes whatever the
  new program does. Convert those to run the program, and prove them on the old one, before porting.
- **Evidence:** ready: the first plan said six suites judged the new helpers unchanged. For one helper,
  1 of its 7 tests ran the program; for file operations, the most dangerous code, none of 17 did.

## 2. A port turns accidents into intent
- **Rule:** AG-17 (extends it).
- **Claim:** the old tests hold behaviour that nobody decided. Before porting a test, find the decision
  behind it, or ask again; otherwise the new code makes an accident look like a requirement.
- **Evidence:** open: the count of behaviours with no recorded decision.

## 3. A toolkit also supplies services that are not widgets
- **Rule:** new. SHOULD. Administer.
- **Claim:** before replacing a toolkit, list what the program uses it for besides drawing. Here:
  default applications, the icon theme, removable devices, password prompts for encrypted drives,
  notifications, trash, and launching with focus.
- **Evidence:** ready: `grep` for the toolkit's non-widget calls found 63 distinct ones. The first two
  drafts of the plan did not mention them; they became visible only when the toolkit changed.

## 4. The target's behaviour can rule it out, whatever the language
- **Rule:** new. SHOULD. Eliminate.
- **Claim:** test the target toolkit against the old program's hardest scenario before choosing it.
- **Evidence:** ready, from another project: GTK 4.22.4 read a 1 MiB chunked clipboard transfer as 1
  byte. A program that pastes screenshots would have met it after the port.

## 5. Read the manifest and the advisory, not the reputation
- **Rule:** TC-7.
- **Claim:** two planning assumptions were wrong until the files were read. The `gtk` crate is GTK 3
  (GTK 4 is `gtk4`), so a sister project was taken for GTK 4 by both its owner and the agent. And the
  GTK 3 bindings' "unmaintained" advisories (RUSTSEC-2024-0415 and others) had been withdrawn.
- **Evidence:** ready: `gtk = "=0.19.0"` with feature `v3_24`; `withdrawn = "2026-08-14"`.

## 6. Check a new interface by walking the old code through it
- **Rule:** new. SHOULD. Administer.
- **Claim:** before building on a new library's interface, take the old program's code for the same job
  and follow each path through the proposal. Reading the proposal alone finds what is wrong in it; the
  old code finds what is missing from it.
- **Evidence:** ready: a proposed interface for an application-drawn view read as complete. Walking
  2,250 lines of the old view through it found four gaps that would have forced a redesign, among them
  that the old code fetched icons from inside its draw function, which the new one rightly forbade
  without offering another place.

## 7. Review the old code as hard as the plan
- **Rule:** new. SHOULD. Engineer.
- **Claim:** "same results as the old program" makes the old program's bugs the specification. Have the
  code that can lose data reviewed before it becomes the referee, and keep a reviewed list of intended
  differences.
- **Evidence:** ready: red-teaming the plan found two data losses in released, sanitizer-clean, fuzzed
  C: a move between disks deleted a source that had changed since it was copied, and one whose copy had
  failed. Both have tests that failed first.

## 8. "Carry on" is not "it worked"
- **Rule:** TS-5 (related). MUST. Eliminate.
- **Claim:** when an operation can be done, skipped or stopped, return a type with those three cases. A
  boolean meaning "carry on" will be read as success by some caller.
- **Evidence:** ready: the second loss above. The copy returned true after an error the user chose to
  skip; its caller then deleted the original. And again, found by comparing the two versions on
  random trees (12): a skipped copy was remembered as the first of a file's hard links, so the next
  link became one to the old file it had failed to replace. Wrong contents, no error.

## 9. Prove that the safety net works inside the sandbox
- **Rule:** new, near ER-7. SHOULD. Engineer.
- **Claim:** a system-call filter also applies to the program's own failure paths. Test a caught panic,
  running out of memory and the error message under the filter, not only the normal path.
- **Evidence:** ready: `catch_unwind` around an SVG renderer was dead code. Rust's panic message names
  the thread by its system id, `gettid` wasn't on the allow list, and the kernel killed the process
  before the unwind. Every test of the normal path passed. And the
  test that read `Seccomp: 2` from `/proc` passed with the filter removed: the container's own filter
  sets it. Count `Seccomp_filters` against the test's own.

## 10. A dependency's defaults are part of its interface
- **Rule:** TC-7 (related). SHOULD. Administer.
- **Claim:** before giving a parser a stranger's file, read what its default options may open.
- **Evidence:** ready: `usvg::Resolvers::default()` reads any local file an SVG names as a picture.

## 11. The age of what a new package brings, not only its own
- **Rule:** TC-4, for Rust. SHOULD. Engineer.
- **Claim:** cargo resolves the packages under a pinned one to the newest there is. Check the publish
  date (`pubtime` in the registry's index) of every version in `Cargo.lock`.
- **Evidence:** ready: one exact pin, 15 days old, brought in packages published 1, 3, 5 and 7 days
  before. `tools/package-ages` refuses them.

## 12. Let the two versions check each other, on random input
- **Rule:** new. MUST where data can be lost. Engineer.
- **Claim:** while both exist, run both on two copies of random input and compare everything: what they
  ask, what they say, what is on the disk. Each is the other's judge, and a difference is a bug in one
  of them. The chance ends when the old one is deleted.
- **Evidence:** ready: about 1,500 random file operations took 75 seconds on four cores and found a
  silent corruption in the released C (8) that sanitizers, fuzzing, 17 unit tests and a review had
  not. `tests/programs/same.py`. For the wire format
  the same, 385,000 random messages: `tests/programs/proto.py`, whose generator writes the format a
  third time, from its description.

## 13. Fail every system call once, and die at every one once
- **Rule:** new. MUST for code that writes what users can't get back. Engineer.
- **Claim:** `strace -e inject=CALL:error=EIO:when=N`, and `signal=KILL`, for every N that an operation
  makes, with one invariant: nothing is lost, nothing is half there, no failure goes untold. It needs
  no hooks in the program, whatever language it is in, and the same log proves what no result shows:
  `RENAME_NOREPLACE`, `O_NOFOLLOW`, and `fsync` before `rename`.
- **Evidence:** ready: 1,400 faults in 18 seconds. In the C it found that a folder listing that failed
  half way was taken for a whole one (readdir says both the same way): a copy without some of its
  files, reported as complete. `tests/programs/faults.py`.

## 14. Rust can't tell that closing a file failed
- **Rule:** new, near ER-2. SHOULD. Engineer.
- **Claim:** dropping a `File` ignores the error of `close`, where NFS, SMB and sshfs report writes that
  failed. The C checked it, so the port would have lost a check without a trace. Sync the file first
  where the filesystem is of such a kind.
- **Evidence:** ready: `settle` in `crates/fs/src/copy.rs`.

## 15. A fuzz target's own checks rot, and then hide what is behind them
- **Rule:** TS-16, addition. SHOULD. Engineer.
- **Claim:** seed every fuzz target with at least one accepted input of every kind it handles, made by a
  generator. A target that nothing valid ever reaches passes for ever.
- **Evidence:** ready: a check in the C protocol target had not followed a new kind of request. It would
  have aborted on any valid one; in months of runs the fuzzer never made one. Generated seeds hit it
  at once.
- **Also seen:** the same in the port's own golden file. 1,062 random inputs held no frame whose only
  fault was a file name of `..`, so a decoder that let it pass went unnoticed until that bug was
  planted. Put each bad value in each place on purpose, and check that the frame is accepted with a
  good value there: otherwise it may be refused for another reason.

## 16. A static program may not ask the system who a user is
- **Rule:** new, near BD. SHOULD. Eliminate.
- **Claim:** `getpwuid` and its like load the machine's own NSS modules, which a static glibc program
  can't do safely, and `std::env::home_dir` calls it when `HOME` is unset. Read `/etc/passwd`, then ask the
  `getent` program, for the users that come from elsewhere.
- **Evidence:** ready: `crates/programs/src/users.rs`. In return `quoin-serve` needs nothing of the machine
  it is sent to, starts in 0.8 ms rather than 2.8, and holds half the memory (3.2 MiB for 6.3 with
  100,000 files watched).

## 17. Give the old and the new server the same window
- **Rule:** with 12. SHOULD. Engineer.
- **Claim:** where the programs speak a protocol, write the other end once more, in a third language, from
  its description. It asks both the same, lies to both, goes away in the middle, and needs no hooks in
  them. A program that they run (`git`) can be replaced by a script that says invented things.
- **Evidence:** ready: `tests/programs/serve.py`; 8,000 invented answers of git, read the same by both.

## 18. An unusual value must cost only itself
- **Rule:** TS-16, addition. SHOULD. Engineer.
- **Claim:** a list in which one item can't be passed on must lose that item, not the list. Let a fuzz target
  check that what a parser gives is something the next step takes, rather than only that it doesn't panic.
- **Evidence:** ready: a repository can hold a file name of over 255 bytes, from another filesystem. It couldn't
  be sent, so the whole folder would have been without its git status. Found by the target's own check
  within seconds; 8,000 comparisons with the C hadn't.

## 19. Look for what one version does that the other forgot
- **Rule:** with 12. SHOULD. Engineer.
- **Claim:** while porting a loop, write down what each of its steps relies on. The old code's order of
  steps is a claim to be checked, not a recipe.
- **Evidence:** ready: after the kernel dropped events, the C looked whether its folder was still there, then
  read the rest of the events, and forgot what those said: a folder deleted at that moment stayed on
  the screen (`src/scanner.c`, fixed).

## 20. Tick the plan off when a milestone ends
- **Rule:** new, near AD. SHOULD. Administer; Engineer where a test can state the promise.
- **Claim:** a gate shows that what was written works, never that something promised was forgotten. Before
  a release, read the plan's own list for it, item by item, and point at the test for each.
- **Evidence:** ready: the plan said that the server refuses a Linux older than 5.8, where a failed write
  can go unreported and a move then loses the file. It was published without that, every check green.

## 21. Compare pure rules by asking both, with inputs that are nearly right
- **Rule:** with 12 and 15. SHOULD. Engineer.
- **Claim:** one small program per version that answers the same questions, and a script that makes them up.
  Build the inputs from the pieces that the rules are about, then damage some. For letters, ask about
  every one there is: 1.1 million take a second. What differs on purpose is left out in the script,
  with the reason beside it.
- **Evidence:** ready: `tests/programs/logic.py`. It found about ten ways in which the new code differed,
  the old library's undocumented rules among them (what follows `?` in a `file:` address is dropped), and
  one fault of the old code: a broken `Types=` passed over in a file that promises to refuse mistakes.

## 22. A lock lives as long as any copy of its file
- **Rule:** Rust appendix, new. MUST. Engineer.
- **Claim:** a type that holds an `flock` unlocks it in its own `Drop`. Closing the file isn't enough: a program that
  another thread is just starting has every open file of this one until it runs, close-on-exec or not,
  and the lock with them.
- **Evidence:** ready: `crates/client/src/record.rs`. About one test run in three found a copy still locked by
  nobody; with the explicit unlock, none in twelve. The C has the same hole.

## 23. One gate at a time, by a lock
- **Rule:** with DE. SHOULD. Engineer.
- **Claim:** the build's entry point takes a lock on its output folder and refuses a second run. Two at once
  judge each other's half-built files, and either may say "passed".
- **Evidence:** ready: `./build`. An agent took a background run for finished, and started the next one beside it.

## 24. When a library is replaced, read its source; don't guess it from outside
- **Rule:** with 12 and 21. MUST where users see the result. Administer, then Engineer by the comparison.
- **Claim:** asking both versions finds that they differ, never why. After the second unexplained difference, stop
  adjusting and read the code. Then compare again, with made-up inputs, until thousands agree.
- **Evidence:** ready: which application opens a file (`crates/desktop/src/applications.rs`). Each round of guessing
  repaired one case in some hundred and broke another. After reading GLib's own 5,000 lines the rules were
  written once: 1,500 made-up desktops and 997 real types agree.

## 25. Ask the service that the old toolkit asked
- **Rule:** with 7. SHOULD. Substitute.
- **Claim:** a toolkit's desktop features are often a thin client of a service that is there anyway. Speak to that
  service, and its rules stay in one place. Going one layer deeper means writing them again.
- **Evidence:** ready: drives. The plan was to ask UDisks2. What is shown, and as what, is decided above it, by gvfs:
  some twenty rules, from hidden loop devices to other seats. Asking gvfs replaced them with a table of fields.

## 26. A planted bug must reach the test that it is for
- **Rule:** with TS. MUST. Engineer.
- **Claim:** a plant that the compiler or linter refuses proves nothing about the test. Name the stage that has to
  catch it, and fail when an earlier one does. A plant that nothing catches is a missing test, not a bad plant.
- **Evidence:** ready: `tools/plants.txt` names the stage. For the client some were first caught too early, and
  two by nothing: both were real gaps ("another build answers", "tried again quickly after success").

## 27. "Cancelled" must be true

- **Claim:** work that is queued for another process or machine is not cancelled by no longer waiting for it. Send
  nothing until there is somebody to receive it, or wait until they say that they stopped.
- **Rung:** Eliminate: before the connection stands, there is nothing queued.
- **Evidence:** a scenario with a machine that never answers: Cancel did nothing until the connection timed out, in the
  old program too. The obvious fix, to return at once, would have left the work in the queue, to be done as soon as the
  machine answered.
- **Prior art:** at-most-once delivery; Go's advice that a cancelled context doesn't undo what was sent.

## 28. Comparing with the old program can't show the bugs they share

- **Rule:** with 2 and 12. MUST. Administer: a review by somebody who wasn't there.
- **Claim:** a port that is judged by its predecessor inherits its mistakes with a clean record. Before the switch, have the
  code that can lose data or be attacked reviewed by a reader who has neither the old code's reasons nor the port's.
- **Evidence:** 122 made-up runs of file operations, the same in both programs. The review then found, in both: a repository
  whose own settings had `git status` run a program; Replace with a link to the file that is being replaced, which destroyed
  it; and a hard link made to a file that had been replaced since.

## 29. A function left of `||` runs without a shell's `-e`

- **Rule:** with SH. MUST. Engineer: ShellCheck's optional `check-set-e-suppressed` (SC2310).
- **Claim:** two things turn bash's `errexit` off. In `$(…)` it is off unless `shopt -s inherit_errexit` or POSIX mode is on.
  And in whatever runs left of `||` or `&&`, or as an `if`'s condition, it is off to any depth, with that option too. So
  `folder=$(release) || exit 1` looks careful, and passes over each failure inside `release` but the last command's.
- **Evidence:** a gate that fails: the release was made from the last build, exit 0. The first repair added the option and the
  `|| exit 1`, and held only because the gate's own line got an `|| exit 1` too. An install test added later, in the same
  function, could fail unnoticed. The standard's session found it by reading the lesson. With stand-ins: installed and exit 0
  before, stopped with 1 after, once the `||` was gone.
- **Also:** `local x=$(…)` hides the status as well, so the declaration is a line of its own.

## 30. Looking at a stranger's repository runs programs

- **Rule:** with BD. MUST. Eliminate, where git allows it.
- **Claim:** `git status` can start a filter, a submodule's filter or a transport that the repository's own configuration
  names. A program that only wants to colour a folder overrides those by command line and environment, and has a test in
  which every such program leaves a mark if it is run.
- **Prior art:** git's `safe.directory`, which asks who owns it: whoever unpacks an archive owns what is in it.

## 31. A table of parity names tests of the whole

- **Rule:** with 6. MUST. Engineer: the script that compares the lists accepts only tests of the program that the user has.
- **Claim:** a feature whose parts are all tested can still be missing. "Covered by the library's tests" hides exactly that
  nothing calls the library.
- **Evidence:** icons and names from AppImages: found, cached and tested behind the window, never asked for by it. The
  table had the row, with the parts as its proof. It was seen when a reviewer asked what the names would hide.

## 32. A stand-in refuses what it doesn't know

- **Rule:** with TS. MUST. Engineer.
- **Claim:** a stand-in for a program that answers every question the same way makes a test pass without testing, as soon as the
  product asks something new. It fails loudly for an unknown question.
- **Evidence:** the stand-in for git got a second kind of question and gave it the first kind's answer. Two versions were still
  "the same" on most seeds; one seed showed that their errors differed.
