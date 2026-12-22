Read docs/claude-notes.md at the start of every session. It holds ground rules and all durable project context.

Quoin is being ported from C to Rust: docs/rust-plan.md is the approved plan.

## House standard (RP-6)

[Paranoid](https://github.com/odclcslkrpb5k/paranoid-typescript), core plus the Rust appendix, for
everything under `crates/`. Last read at `ef36273741881a91c95bc7f46d71674711021c98` (2026-12-22);
re-read it at the start of every milestone. Send it proposals, never edit it.

Deviations, by the user's decision:
- **No CI and no git hooks:** the release gate is the control. `./build publish` refuses anything the
  full gate hasn't passed for that exact commit.
- **Cargo workspace under `crates/`,** as in the user's other Rust projects.
