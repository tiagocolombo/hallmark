---
id: L-0233
kind: rule
scope: ["src/merger.rs"]
lens: correctness
source: ["H-0080/F2"]
status: accepted
used: 0
---
# The merger reads dependency phrases only from the PR's own commits, the range base..head, never from recent history on the base.

Reading the last N commits of the head pulls in commits already on the base, so a 'Blocked by #N' line that a person merged to main makes every later PR wait on #N. Squash merges in this repo carry every commit message, which makes the problem likely. Check with a test that puts a dependency phrase on main before the PR branches and asserts the PR does not wait on it.
