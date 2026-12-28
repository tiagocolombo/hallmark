---
id: L-0527
kind: rule
scope: ["src/builder.rs"]
lens: correctness
source: ["H-0142/F1"]
status: accepted
used: 0
---
# A build cut off by a rate limit writes no run_failed, so a Builder check that needs proof of a run must read the run's stream file instead.

run_metered records no run_failed event when a run stops at Claude's plan limit, so a check that asks whether a run happened from failure events finds none. The item then looks held for someone else's edits. Take the run's stream file as the proof that it ran, and test a run cut off by the limit so the false hold would show.
