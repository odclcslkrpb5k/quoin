# Reviews of the Paranoid standard's tools

Nothing is adopted blindly (AD-7): read a tool before its commit is pinned in `Dockerfile.rust`, and
the whole change before the pin moves. One section per commit, newest first. A flaw is reported to
the standard and corrected there; the pin waits.

## ffae2faebb04f066c1b4bc926e34b473a8d748bf

From: none
Ran: the diff from 09a8c6a, read; that commit and the ones before it were reviewed in the same owner's Cartouche (its docs/tool-reviews.md: sources read, tests run, compared with that project's own checks), which this relies on. What the tools run, write and delete was looked up in their source here: cargo, git and grep; files under .cache, and the two lists they are told to --record
Found: nothing. The change lists failed allocations inside code std holds compiled. Still not listed, by its README: those of HashMap::insert, str::to_lowercase, String::from_utf8_lossy and Read::read_to_end
