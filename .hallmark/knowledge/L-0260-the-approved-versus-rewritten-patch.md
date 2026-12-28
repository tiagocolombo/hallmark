---
id: L-0260
kind: rule
scope: ["src/assayer/rebased.rs"]
lens: correctness
source: ["H-0082/F1", "H-0082/F10"]
status: accepted
used: 0
---
# The approved-versus-rewritten patch comparison in rebased.rs must keep hunk context lines and hunk positions, never -U0 or bare @@ headers, because a moved hunk is a different change.

With zero context, a hunk is only its -/+ lines and matches the same edit applied elsewhere in the file, so a moved approved hunk would be carried with no review. Test this with a fixture where the same deletion moves from one function to another and assert that it is reviewed, not carried. Any change to the diff arguments in change() needs that test to still fail when reverted.
