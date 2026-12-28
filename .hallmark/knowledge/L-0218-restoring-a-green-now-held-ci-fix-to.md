---
id: L-0218
kind: rule
scope: ["src/delivery.rs", "tests/delivery.rs"]
lens: security_tenancy
source: ["H-0078/F3"]
status: accepted
used: 0
---
# Restoring a green-now held CI fix to shipped must check that the PR head still equals the hallmarked sha and that the worktree is clean, and each of those guards needs a test that fails when it is removed.

A PR that someone else pushed to, or a worktree with uncommitted edits, must stay in development, because restoring it to shipped would close the item at the old hallmarked sha and clear the inbox entry over unreviewed commits. Existing tests wrote the PR head equal to the shipped sha, so deleting the head check or the dirty check passed unnoticed. Write one test per guard that fails when that guard is deleted.
