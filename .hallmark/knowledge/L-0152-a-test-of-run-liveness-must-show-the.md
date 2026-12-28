---
id: L-0152
kind: rule
scope: ["tests/trace.rs", "src/runner.rs"]
lens: evidence
source: ["H-0054/F6"]
status: accepted
used: 0
---
# A test of run liveness must show the runner itself holds the run lock while the run is going, not only that a reader treats a lock held by the test as live.

A test that takes the lock itself only exercises the reader; removing the runner's lock keeps every test green. The test should sample the lock from inside or during a running headless run, and check it is held then and released after the end line. Tests that look only at the stream after the run cannot catch a lock that is dropped early.
