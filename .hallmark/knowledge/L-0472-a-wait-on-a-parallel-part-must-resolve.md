---
id: L-0472
kind: rule
scope: ["src/backlog.rs", "src/commands/new.rs"]
lens: correctness
source: ["H-0128/F9"]
status: accepted
used: 0
---
# A wait on a parallel part must resolve to its parent item before the merged check, because a part merging into its parent does not land work on the base.

Treating the part as merged lets a start branch from a main that lacks the parent's work. Resolve the Lead's target to the parent for both the merged check and the reply text. A test should split an item, merge one part, and confirm the waiting item is still blocked.
