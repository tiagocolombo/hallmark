---
id: L-0253
kind: rule
scope: ["src/shipper.rs"]
lens: correctness
source: ["H-0071/F9"]
status: accepted
used: 0
---
# A review comment posted after a rebase must say the gates were served from the cache when every gate in the carried rebase came from the cache, not that they passed again.

When the shipper posts an update comment for a rebase that carried the hallmark with no gate run, the wording must match what happened: a rebase onto a tree whose gates already passed reuses cached results, so claiming they ran again is false. Check that the comment branches on whether every run in the rebased event is cached, and pin both arms with a test.
