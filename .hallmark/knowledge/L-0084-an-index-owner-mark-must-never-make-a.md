---
id: L-0084
kind: rule
scope: ["src/index.rs"]
lens: operability
source: ["H-0034/F2"]
status: accepted
used: 0
---
# An index owner mark must never make a build skip event sync, because a dev build with extra Item fields would then freeze the installed hall's readers for the mark's lifetime.

Worktree builds add Item fields during feature work, and the index is shared under the git common dir, so their mark would otherwise block the installed daemon, hooks and CLI from seeing new events for an hour per cargo run. An older build under a newer owner must still index events and advance offsets. To tell whether it holds, check that sync_rows under a foreign owner still moves the files offsets and updates the touched rows.
