---
id: L-0474
kind: rule
scope: ["src/board.rs", "src/hooks.rs"]
lens: evidence
source: ["H-0128/F10", "H-0128/F18"]
status: accepted
used: 0
---
# The planner's board and the session's open-items list must put started items ahead of backlog items, and a test must place a newer in-progress item after more backlog items than the list holds.

A long backlog can push the work being built out of a list that keeps only the newest items, so the planner and the session miss it. The test must have more backlog items than the cap and a newer started item, so restoring the old take-N cut fails it.
