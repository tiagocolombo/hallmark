---
id: L-0059
kind: rule
scope: ["tests/update.rs", "tests/daemon.rs", "src/daemon/run.rs"]
lens: evidence
source: ["H-0025/F2", "H-0115/F2"]
status: accepted
used: 0
---
# A daemon-loop test must run a real daemon through the failure, because a stop-test on a static state file never reaches the loop's skip paths.

Tests of daemon-touching behaviour must start a real daemon with the fake runner, not run with no daemon, so a regression in stop, start or pid handling fails. The same holds for the loop's state-read skip path and the three-miss stop: a test that only calls hall daemon stop on an unreadable state.json passes even if the loop itself stops. Put a real daemon through the outage and assert it keeps running.
