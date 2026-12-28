---
id: L-0426
kind: rule
scope: ["tests/daemon.rs"]
lens: evidence
source: ["H-0119/F1"]
status: accepted
used: 0
---
# A daemon test that waits for a repo's jobs to run again must assert a job actually ran, because an absent state entry reads as null and passes a not-equal check.

When a repo's state entry is removed on coming back, a check like comparing its result field to a value is true even when no job ran. The assertion has to observe the job itself, such as a state write or a log line that only a started job produces. To tell, change the wiring so a once-skipped repo is left out of the targets and confirm the test fails.
