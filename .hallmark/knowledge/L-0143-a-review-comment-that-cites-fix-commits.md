---
id: L-0143
kind: rule
scope: ["src/shipper.rs"]
lens: correctness
source: ["H-0053/F4"]
status: accepted
used: 0
---
# A review comment that cites fix commits must cite shas that are on the PR head at posting time; after a rebase before shipping, the comment must map the fix to the carried sha or drop the sha.

When freshen rebases the branch onto a moved base, the fix commit sha recorded before the rebase is no longer on the PR. Carry the rebased sha into the review comment, as the carried-rebase case does, and handle the case where the rebase sends the item back to review (carried is None) so a pre-rebase sha is not printed. This was still open in round 3 of H-0053.
