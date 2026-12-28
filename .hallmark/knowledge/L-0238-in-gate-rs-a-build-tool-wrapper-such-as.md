---
id: L-0238
kind: rule
scope: ["src/gate.rs"]
lens: correctness
source: ["H-0066/F3"]
status: accepted
used: 0
---
# In gate.rs, a build-tool wrapper such as cargo xtask, cargo make or cargo run must have all of its arguments checked for push and release triggers, not only the word after the tool name.

The cargo special case once looked only at the subcommand, so `cargo xtask release` and `cargo make release` passed the strict guard while docs say a script whose arguments mention release is denied. Words that name a script or task are part of the command the shell runs. A change to the cargo or make arm in gate.rs should be checked by running a case such as `cargo xtask release` and `cargo run --bin release` in an item worktree, and confirming a deny is returned. Cargo's own aliases may still be read by their first word only.
