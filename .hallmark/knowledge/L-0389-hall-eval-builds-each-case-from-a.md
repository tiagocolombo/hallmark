---
id: L-0389
kind: map
scope: ["src/commands/eval.rs", "tests/eval.rs"]
source: ["H-0105"]
status: accepted
used: 0
---
# hall eval builds each case from a reverted item's first verdict, replays review::request at round 1, and scores blocking findings against the revert's files.

The case comes from the item's Reverted event and its first Verdict, and the replay uses the item as it stood at round 1, with the journal up to that review. Both the old verdict and the replayed one are scored by whether their blocking findings fall in the files git diff-tree lists for the revert. Tests run through the fake runner, and nothing is recorded on the closed item.
