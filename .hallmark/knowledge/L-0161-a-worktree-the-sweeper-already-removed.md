---
id: L-0161
kind: rule
scope: ["src/sweeper.rs", "src/event.rs"]
lens: correctness
source: ["H-0061/F2"]
status: accepted
used: 0
---
# A worktree the sweeper already removed must not be swept again: worktree_removed folds to swept and reopened clears it, so a restored worktree is kept.

After a closed PR is delivered, the user may reopen it and restore the worktree with git worktree add before running hall adopt. If the sweeper still sees the item as closed and delivered, it removes that restored checkout within seconds. The fix is that a swept item is skipped, and reopened resets both swept and delivered so the item is watched again. Check both sides when the item lifecycle folds change.
