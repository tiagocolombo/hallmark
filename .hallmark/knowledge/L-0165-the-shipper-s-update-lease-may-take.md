---
id: L-0165
kind: rule
scope: ["src/shipper.rs"]
lens: correctness
source: ["H-0063"]
status: accepted
used: 0
---
# The shipper's update lease may take origin's branch head instead of the recorded pr_head only when this item hallmarked that commit; any other remote head must still block the update.

A half-failed update can push a commit and then fail before Shipped is recorded, leaving pr_head stale, so every later --force-with-lease is rejected. The fix is to lease on origin's head only when an event of this item records that commit. Reviewers should check that a foreign push (no Hallmark event for that sha) still falls back to the recorded pr_head and is rejected, and that a test covers both cases.
