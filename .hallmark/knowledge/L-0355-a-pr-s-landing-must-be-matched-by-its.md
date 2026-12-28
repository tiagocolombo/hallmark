---
id: L-0355
kind: rule
scope: ["src/reverts.rs"]
lens: correctness
source: ["H-0101/F1"]
status: accepted
used: 0
---
# A PR's landing must be matched by its merge or squash subject before its head, because a merge commit's revert names the merge.

With a merge-commit workflow, the revert's subject and body cite the merge commit, so matching only on the PR head misses it. Try the merge or squash subject first and fall back to the head, since a fast-forward has no merge commit. A test should pass the head the way the tick does and expect the landing found through the merge subject.
