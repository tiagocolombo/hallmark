---
id: L-0453
kind: rule
scope: ["src/git.rs", "src/tui/app.rs", "src/library/librarian.rs", "tests/plan.rs", "src/assayer/mod.rs"]
lens: evidence
source: ["H-0125/F2", "H-0136/F2"]
status: accepted
used: 0
---
# Tests of any base choice, including planning's base checkout, must give origin a newer commit than the local base.

A planning test that uses no remote cannot tell whether the planners read origin's base or the local branch, so every such test needs a bare origin that is ahead of the local base. Assert the planners' directory, its HEAD, and that the local base has not moved. Without this, reading the local name instead of the remote one passes unnoticed.
