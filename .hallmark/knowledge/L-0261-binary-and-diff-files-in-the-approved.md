---
id: L-0261
kind: rule
scope: ["src/assayer/rebased.rs"]
lens: correctness
source: ["H-0082/F2"]
status: accepted
used: 0
---
# Binary and -diff files in the approved-versus-rewritten comparison must be compared by their blob ids (index line kept, --full-index), because git prints only the index line and 'Binary files' for them.

For such files git output has no content lines, so dropping the index line makes any two contents compare equal, and a binary rewrite is carried without review. The comparison must keep the index line for sections that contain 'Binary files' and use full blob ids. Check this with a test that changes a binary asset in the rebase and asserts the change is not carried.
