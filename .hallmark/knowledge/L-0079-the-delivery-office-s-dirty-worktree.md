---
id: L-0079
kind: rule
scope: ["src/delivery.rs"]
lens: operability
source: ["H-0030/F4"]
status: accepted
used: 0
---
# The Delivery office's dirty-worktree hold must use the hold kind of the task that left the changes, so a CI-fix run that leaves uncommitted edits is held as ci_failed, not as a rebase conflict.

failed() and the dirty-worktree check in work() are shared by the rebase task and the CI-fix task. If the hold kind is hard-coded to conflict, the inbox explanation points the human at the base rebase when the real problem is the failing CI. Pass the task's label and hold kind through to the hold, and test a dirty CI-fix worktree separately from a dirty rebase worktree.
