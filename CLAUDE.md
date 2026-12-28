Read docs/claude-notes.md at the start of every session. It holds ground rules and all durable project context.

Quoin was ported from C to Rust in December 2026; the last commit with the C is `09f72a39d3d3`. What is left
of the plan (R6): docs/rust-plan.md.

## House standard (RP-6)

[Paranoid](https://github.com/odclcslkrpb5k/paranoid-typescript), core plus the Rust appendix, for
everything here. Last read at `c3acb42487c89b8b9afa0e9bc2dc334e0e0f7343` (2026-12-23);
re-read it at the start of every milestone. Send it proposals, never edit it.

Deviations, by the user's decision:
- **No CI and no git hooks:** the release gate is the control. `./build publish` refuses anything the
  full gate hasn't passed for that exact commit.
- **Cargo workspace under `crates/`,** as in the user's other Rust projects.
