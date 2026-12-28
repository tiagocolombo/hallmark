---
id: L-0219
kind: rule
scope: ["src/shipper.rs"]
lens: correctness
source: ["H-0078/F4"]
status: accepted
used: 0
---
# A restored event ends the review-comment window in the shipper's reasons, so the next update does not claim a CI fix that no run made.

review_comment reads the events since the last shipped event. A restored event writes no shipped event, so earlier ci_fix_requested reasons would still be listed as fixes in the next update comment. In reasons, a Restored event must clear the reasons before it, and a test should assert that a later update does not say it fixed CI.
