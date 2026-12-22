# From C to Rust: findings

A record of what this migration teaches, kept for the
[Paranoid standard](https://github.com/odclcslkrpb5k/paranoid-typescript), which had nothing on moving
a codebase between languages when it was started (`e7bbe77`, 2026-12-22). Entries follow the
standard's proposal form. Status: **open** (needs evidence), **ready**, **sent**, **landed** or
**declined**.

## 1. The old program's tests judge the new one, across a process boundary
- **Rule:** new. SHOULD. Engineer.
- **Claim:** port the parts that are already separate programs first. The old test suite runs against
  the new binary unchanged, with no glue between the languages.
- **Evidence:** open: to come from the first helper.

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
