---
id: L-0420
kind: rule
scope: ["src/daemon/run.rs"]
lens: operability
source: ["H-0115/F5"]
status: accepted
used: 0
---
# A repeated state-read failure in the daemon loop must be logged once per outage, with a line when it clears, not on every pass.

The loop runs every 200 ms, so logging each unreadable read writes about a kilobyte a second and daemon.log rotates at 1 MiB, pushing out the stop reason that operators read. Keep one shared flag for the outage, log the first failure and a 'readable again' line when a later state update succeeds. Check that both the check path and the skip path use the same flag.
