---
id: L-0468
kind: rule
scope: ["src/backlog.rs"]
lens: correctness
source: ["H-0128/F16"]
status: accepted
used: 0
---
# After a parent PR has merged, the stacking check must look for that item's merged work in the branch, not for the latest base.

Checking for the latest base makes any unrelated merge to main block a start that should stack, and can also accept a branch missing the work. The test is whether the branch contains the merged item's hallmarked commit or its PR's merge commit. A regression test should merge an unrelated commit to main and confirm the start still stacks.
