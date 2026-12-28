---
id: L-0263
kind: rule
scope: ["src/assayer/review.rs"]
lens: operability
source: ["H-0082/F3", "H-0082/F6"]
status: accepted
used: 0
---
# A rebase of a hallmarked commit must journal a rebased event for every outcome: carried:true only after record_verdict has accepted the approval, and carried:false with a reason once per sha for a rebase review or full review.

Writing the carried event before the verdict is recorded leaves a journal saying the approval was carried for an item that was pulled back or never recorded. Writing no event for the non-carried routes leaves hall log and hall status unable to say what the review covered. Test both the pull-back-in-between case and the reason text that log and status print.
