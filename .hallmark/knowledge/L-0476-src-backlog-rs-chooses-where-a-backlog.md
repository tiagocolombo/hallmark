---
id: L-0476
kind: map
scope: ["src/backlog.rs", "src/commands/start.rs"]
source: ["H-0128"]
status: accepted
used: 0
---
# src/backlog.rs chooses where a backlog item's branch starts: it reads each item waited for and its PR's state from GitHub before the repo lock, then stacks on an open PR or starts from the latest base.

hall start calls the lookup in backlog.rs, which uses the index for the waited-for items and GitHub for their PR state, and then picks a stack or the base through a pure choose function. The network reads happen before the repo lock, and the state and WIP limit are checked again under it. The reply's text and reason come from the same decision.
