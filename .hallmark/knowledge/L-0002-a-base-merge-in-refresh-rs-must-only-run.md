---
id: L-0002
kind: rule
scope: ["src/refresh.rs"]
lens: correctness
source: ["H-0023/F3"]
status: accepted
used: 0
---
# A base merge in refresh.rs must only run when the worktree has the item's own branch checked out at the PR head.

Checking only that HEAD equals the PR head and the tree is clean is not enough: after `git switch -c` to new work, HEAD can still match the PR head while the merge lands on the wrong branch, and the push then silently does nothing. Require git::current_branch to equal item.branch as well, and send any other state down the not-at-head path. Verify this when refresh's merge or branch checks change.
