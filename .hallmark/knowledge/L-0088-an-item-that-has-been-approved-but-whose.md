---
id: L-0088
kind: decision
scope: ["anywhere"]
source: ["H-0033", "H-0030", "H-0054", "H-0062", "H-0069"]
status: accepted
used: 0
---
# An item that has been approved but whose branch conflicts with origin/main is pulled back to development by the human, not sent for another review round, whichever files conflict.

H-0069 was approved in round 4 after its configuration.md conflict was resolved, then the human pulled it back to development when origin/main conflicted with the branch again. The ruling was about the merge conflict, not a review finding, and it held even though the most recent review was an approval. So a fresh approval does not protect an item from being pulled back on a later conflict; check origin/main before approving and before proposing ready.
