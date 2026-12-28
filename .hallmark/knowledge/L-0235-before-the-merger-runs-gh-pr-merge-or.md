---
id: L-0235
kind: rule
scope: ["src/merger.rs"]
lens: correctness
source: ["H-0080/F7", "H-0080/F15"]
status: accepted
used: 0
---
# Before the merger runs gh pr merge or holds an item, it must fold the item again under the lease and check that it is still closed, not held, not merged or delivered, with no rebase or feedback pending, and that the head still equals pr_head.

The merger judges the item and then calls GitHub and git, which takes seconds. Meanwhile the delivery-watch, which takes no lease, can reopen the same item for a human comment. A merge or a hold recorded on an item that is back in development then strands the feedback run. Re-check the item state under the lease before the command and before appending any hold, and use --match-head-commit as the last guard.
