---
id: L-0375
kind: rule
scope: ["src/assayer/review.rs", "src/assayer/mod.rs"]
lens: correctness
source: ["H-0102/F6"]
status: accepted
used: 0
---
# A review step added after the frozen checkout must recheck item state and sha, and its time must be inside the lease.

A verifier that runs for up to ten minutes after the reviewer can overlap a pull-back or a lease expiry, so another assayer may claim the item. After any added step, the review must check the state and frozen sha again and take the same discard path as the reviewer's late-move case, and the lease term must add the step's time. A test should run a pull-back inside the added step and assert the discard message and no verdict.
