---
id: L-0373
kind: rule
scope: ["src/assayer/verify.rs", "src/runner.rs"]
lens: correctness
source: ["H-0102/F4"]
status: accepted
used: 0
---
# A review timeout of 0s means no limit, so a timeout derived from it must not be clamped down to one second.

The runner treats a zero timeout as unlimited, but a naive clamp of a derived timeout to a 1 to 600 second range turns 0 into 1 and kills every verifier run at once. Any code that derives a run's timeout from the reviewer's budget must map 0 to the cap and then clamp. A test should set the review timeout to 0s and assert the verifier's timeout is the cap, not the reviewer's.
