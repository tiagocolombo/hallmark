---
id: L-0379
kind: rule
scope: ["src/merger.rs"]
lens: correctness
source: ["H-0103/F5"]
status: accepted
used: 0
---
# Judging and read-only merger commands must write nothing; a tier wait is lifted only inside merge() when it is about to merge.

A read-only listing that calls the judge must not append a release to the journal, because the fold counts any release of a tier hold as a person's approval. Only the actual merge path may lift the wait, inside its own transaction. Confirm by checking that a queue listing leaves the journal byte-identical while a hold is waiting for approvals.
