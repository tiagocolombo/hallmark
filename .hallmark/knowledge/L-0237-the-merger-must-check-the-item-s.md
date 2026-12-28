---
id: L-0237
kind: rule
scope: ["src/merger.rs"]
lens: correctness
source: ["H-0080/F8"]
status: accepted
used: 0
---
# The merger must check the item's worktree is clean before it judges a PR behind and reopens the item for a rebase, because a reopen onto a dirty worktree is held and blocks the base.

Delivery's rebase work holds an item whose worktree has uncommitted changes, and a held rebasing item stops every other behind PR on that base. So the clean-worktree check must run before the freshness and lit checks, not after Behind. A test should dirty a file in the worktree after main changes that file and assert the item is not reopened.
