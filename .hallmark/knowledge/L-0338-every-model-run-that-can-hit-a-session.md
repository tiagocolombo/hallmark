---
id: L-0338
kind: rule
scope: ["src/intake.rs"]
lens: first_principles
source: ["H-0095/F6", "H-0095/F8", "H-0095/F11"]
status: accepted
used: 0
---
# Every model run that can hit a session limit, including the Front Desk split, must record the daemon pause, and its test must script a rate-limit failure for that role.

A pause that exists only in a run's failure reason gives no inbox entry, no notification and no retry after the reset. The Front Desk kept a rate-limited request as one item and never retried the split, so its reason must name the real next step. A test must fail if the rate-limit branch is deleted or widened to every failure.
