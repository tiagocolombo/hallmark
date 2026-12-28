---
id: L-0526
kind: rule
scope: ["src/shipper.rs"]
lens: operability
source: ["H-0139/F3"]
status: accepted
used: 0
---
# A shipper dirty-check that fails for a base in a missing worktree must become a hold naming the path, not a worker error.

A worktree folder that was deleted without pruning makes git status fail, and a worker error repeats on every tick for the oldest item, blocking the queue behind it. The reason should name the path and git worktree prune. A test should assert one held event and an unmoved base.
