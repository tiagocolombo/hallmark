---
id: L-0419
kind: rule
scope: ["src/daemon/run.rs"]
lens: correctness
source: ["H-0115/F1"]
status: accepted
used: 0
---
# In the daemon loop, a state.json read error must never count as a missing state; only a read that succeeds with no file counts toward the stop.

Ctl::check in src/daemon/run.rs must use the strict state load, so an unreadable file during a burst of open-file pressure is logged and skipped while the miss counter and stop flag stay untouched. Using the lenient load, which returns None for both missing and unreadable, lets three transient EMFILE reads (about 600 ms) stop the daemon cleanly. A test that holds the state file unreadable for a few seconds and checks the daemon still runs fails if this regresses.
