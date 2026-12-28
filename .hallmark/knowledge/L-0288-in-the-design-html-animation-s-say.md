---
id: L-0288
kind: rule
scope: ["docs/design.html", "docs/images/**"]
lens: correctness
source: ["H-0086/F2", "H-0086/F9"]
status: accepted
used: 0
---
# In the design.html animation's say(), branches keyed on the origin room of a journey must come before the general branches keyed on the destination room, or they never run.

The general to-keyed returns for test and repair fire first and swallow the new deliver-origin cases, so the rebase and CI journeys silently take the old path. When adding a journey or a from-branch to say(), trace one journey through each branch in order and confirm the new branch is reached. The same check applies to the journey comments, which must match the route the code runs.
