---
id: L-0347
kind: rule
scope: ["src/assayer/prompt.rs"]
lens: correctness
source: ["H-0100/F4"]
status: accepted
used: 0
---
# The last-round prompt must not tell the reviewer that restating findings is useless, since that reads as lowering the bar.

The section changes what the escalation summary says, not how strict the ruling is. Flag wording that tells the reviewer a rejection with the same findings is not useful, because on the last round a correct rejection of a still-broken fix must stay open. Check that the text says every open finding is still ruled on as it stands.
