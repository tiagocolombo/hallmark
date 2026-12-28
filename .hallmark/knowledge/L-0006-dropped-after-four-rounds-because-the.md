---
id: L-0006
kind: decision
scope: ["src/refresh.rs", "src/commands/new.rs"]
lens: correctness
source: ["H-0023"]
status: accepted
used: 0
---
# Dropped after four rounds because the branch stacked on an unapproved earlier commit of H-0018 and the reopen defect was still open, so the human chose to resend it later.

The human ruled that a change which builds on a predecessor commit that is not the hallmarked one, and which still ships a defect the predecessor fixed, is not to be escalated for another round. The item was dropped and the human said they would send it again. For similar cases, a dependency on an unmerged earlier item should be rebased onto the approved commit before a fresh review rather than patched around.
