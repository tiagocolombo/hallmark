---
id: L-0509
kind: rule
scope: ["src/intake.rs"]
lens: correctness
source: ["H-0136/F1"]
status: accepted
used: 0
---
# Any file read for planning must come from the resolved base commit, never from the base branch's local name.

The repository map and the planners' file reads must use the commit that was resolved for the planning run, because a local base branch can lag origin and show old rules files beside new paths. Tell this by checking whether a read names a branch (such as main) rather than the resolved revision. A test with origin ahead of the local base must assert the newer content appears and the older is absent.
