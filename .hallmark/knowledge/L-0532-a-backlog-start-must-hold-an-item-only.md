---
id: L-0532
kind: rule
scope: ["src/autopilot.rs", "src/commands/start.rs"]
lens: correctness
source: ["H-0141/F1", "H-0141/F6"]
status: accepted
used: 0
---
# A backlog start must hold an item only for its own branch clash, and only once another item has started.

Autopilot's look over the backlog must not hold every item when one failure is shared by the whole repository, such as a broken worktree command or a full disk. Only WRONG_STATE (the branch already exists) should hold an item; other failures are returned, logged, and the look moves to the next item. A test should give every item the same failure and assert none is held.
