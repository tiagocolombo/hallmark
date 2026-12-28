---
id: L-0357
kind: rule
scope: ["src/reverts.rs"]
lens: correctness
source: ["H-0101/F4", "H-0101/F8"]
status: accepted
used: 0
---
# The revert window counts from the PR's merge time, delivered_at, not from the item's state_since.

A closed item's state_since is its ship, which can be weeks before the merge. Measuring from it drops reverts that fall inside the stated 30 days after merge. Pin the window with a test whose ship and merge dates differ.
