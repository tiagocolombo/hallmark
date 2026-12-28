---
id: L-0384
kind: rule
scope: ["src/commands/eval.rs"]
lens: correctness
source: ["H-0105/F1"]
status: accepted
used: 0
---
# A replayed review of an earlier round must clear the item's hallmark_sha, or prepare turns it into a rebase review of later fixes.

When hall eval replays a reverted item at its first review, a hallmark_sha left over from a later approved fix makes the prompt compare the approved and rewritten patches, so the replay reviews only the fixes. Clearing hallmark_sha in the replayed item makes the replay a plain round-1 review. A test should give the first verdict to an earlier commit and a hallmark to a later one, then assert the replay still reviews the full change.
