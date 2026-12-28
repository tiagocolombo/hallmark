---
id: L-0531
kind: map
scope: ["src/builder.rs", "tests/builder.rs"]
lens: first_principles
source: ["H-0142"]
status: accepted
used: 0
---
# src/builder.rs picks one buildable item per daemon tick, claims its lease, and runs one headless build in its worktree that must end in propose-ready.

A tick skips items that a session has joined, that are adopted, that have a Delivery office request or open parts, and that are pulled back with a real reason. It checks the budget and pauses before the run, marks the person's words given only once the item is proposed, and holds the item after two failed runs. A tick with nothing to build starts no model run.
