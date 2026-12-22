Read docs/claude-notes.md at the start of every session. It holds ground rules and all durable project context.

Quoin is being ported from C to Rust: docs/rust-plan.md is the approved plan.

## House standard (RP-6)

[Paranoid](https://github.com/odclcslkrpb5k/paranoid-typescript), core plus the Rust appendix, for
everything under `crates/`. Last read at `a7f4ea2ce0bc3682aa1e99382f0b4e560d0919f1` (2026-12-22);
re-read it at the start of every milestone. Send it proposals, never edit it.

Deviations, by the user's decision:
- **No CI and no git hooks:** the release gate is the control. `./build publish` refuses anything the
  full gate hasn't passed for that exact commit.
- **Cargo workspace under `crates/`,** as in the user's other Rust projects.
