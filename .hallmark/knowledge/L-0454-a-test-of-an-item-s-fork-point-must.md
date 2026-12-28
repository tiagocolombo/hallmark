---
id: L-0454
kind: rule
scope: ["src/git.rs"]
lens: evidence
source: ["H-0125/F5", "H-0125/F6", "H-0125/F7"]
status: accepted
used: 0
---
# A test of an item's fork point must remove the merge path or the reflog path in turn, so each lookup is shown to be needed.

The merge-commit lookup and the reflog fallback overlap on a branch that still has its reflog, so deleting either one can pass unseen. Tests must expire the branch reflog or fast-forward the item, and must add a second merge to prove the range stays on the item's fork point. Rebase onto a newer base and a reset to a newer base each need their own test, as the creation point otherwise wrongly claims others' commits.
