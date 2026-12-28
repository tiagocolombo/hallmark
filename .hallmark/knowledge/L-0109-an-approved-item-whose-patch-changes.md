---
id: L-0109
kind: decision
scope: []
source: ["H-0038", "H-0054"]
status: accepted
used: 0
---
# An approved item whose patch changes during a rebase is pulled back to development by the human and reviewed again, not merged on the earlier approval.

The human pulled H-0038 back after rebasing it onto main changed the patch, even though the approval covered the earlier diff. H-0054 was pulled back on the same ground after its round-5 commit was rebased and the patch changed. The reason is that the approval was for different code. A rebase that alters the diff, not only the base, should send the item back for a fresh review round.
