---
id: L-0466
kind: rule
scope: ["src/commands/new.rs", "src/intake.rs"]
lens: correctness
source: ["H-0128/F1"]
status: accepted
used: 0
---
# A request filed with --backlog must never be merged into an item already in progress; a merge must become a follow-up that waits for the target.

With --backlog the planner's merge answer would otherwise append scope to an item in development or awaiting_you and return before any backlog item is built. The request must always produce its own backlog item, with the target as its after wait. Check by running hall new with --backlog and a merge answer, and confirming a new backlog item exists and the target's journal is unchanged.
