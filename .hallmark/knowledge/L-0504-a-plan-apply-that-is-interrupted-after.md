---
id: L-0504
kind: rule
scope: ["src/commands/apply.rs", "src/plans.rs"]
lens: correctness
source: ["H-0134/F4"]
status: accepted
used: 0
---
# A plan apply that is interrupted after creating an item must still book that item's planning cost on rerun.

Apply recognises finished work by its plan mark, so a rerun can record a decision as applied without booking its share if the process stopped before the planning cost was written. The planning_cost event should carry the plan step, and the rerun should book the share only when it is missing. Test by deleting only the planning_cost lines and checking each share is booked exactly once.
