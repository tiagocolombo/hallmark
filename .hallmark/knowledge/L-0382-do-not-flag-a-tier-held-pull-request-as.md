---
id: L-0382
kind: false-positive
scope: ["src/event.rs", "src/merger.rs"]
lens: correctness
source: ["H-0103/F11", "H-0103/F15"]
status: accepted
used: 0
---
# Do not flag a tier-held pull request as stuck after a reopen: every accepted move clears the hold in the fold.

A pull request waiting for approvals that falls behind the base is reopened for a rebase, and the fold clears any hold on every accepted state move, so the hold does not persist. A release event written before a reopen therefore only records why the wait ended and does not guard the reopen. Check event.rs before reporting the hold as persisting.
