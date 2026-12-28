---
id: L-0374
kind: rule
scope: ["src/runner.rs"]
lens: correctness
source: ["H-0102/F5"]
status: accepted
used: 0
---
# A run marked no_hold must never write an item-level budget hold, even when it hits the per-item cap.

The per-item budget check runs after a review run finishes, so a verifier run that crosses the item cap can append a held event that the verdict clears only moments later. The Item-level hold must be skipped when the request has no_hold set, as the run-level hold already is. A test should use a per-item cap below the run's spend and assert no held event is written.
