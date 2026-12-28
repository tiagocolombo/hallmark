---
id: L-0364
kind: rule
scope: ["src/assayer/security.rs", "src/assayer/review.rs"]
lens: correctness
source: ["H-0104/F1"]
status: accepted
used: 0
---
# A later run in a review round that is stopped by a budget cap or plan limit must hold or pause the item with no verdict recorded.

The security pass ran after the main review had already decided to approve, and a budget stop there still recorded the approval, so the change shipped without the pass. Any stop returned from a later run of a round must end the round before the verdict is recorded. A test should show the item held or paused and no approving verdict written.
