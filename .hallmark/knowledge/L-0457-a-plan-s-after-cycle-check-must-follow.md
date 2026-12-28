---
id: L-0457
kind: rule
scope: ["src/plans.rs"]
lens: correctness
source: ["H-0127/F2", "H-0131/F5", "H-0131/F20", "H-0131/F21"]
status: accepted
used: 0
---
# A plan's after-cycle check must follow merges into an existing item and merges already in the plan, and a re-planned merge must drop its old wait on that same target.

A held story re-planned as a merge into an item may already carry a wait on that item from its first planning, and the check then reads the merge as waiting for itself and refuses a valid merge. Merges earlier in the plan can also deadlock with a follow-up that a re-plan creates for their target. Tell a fix with a test that puts an older merge at an earlier index than the re-planned story, and another that re-plans a story whose old wait is its own merge target.
