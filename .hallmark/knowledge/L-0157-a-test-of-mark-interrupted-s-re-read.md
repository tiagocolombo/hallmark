---
id: L-0157
kind: rule
scope: ["tests/trace.rs", "src/trace.rs"]
lens: evidence
source: ["H-0054/F9"]
status: accepted
used: 0
---
# A test of mark_interrupted's re-read must call it with info read before the run's end line while the lock is free, or reverting the re-read passes unnoticed.

The re-read that keeps a run which just ended from reading as interrupted is only exercised when the stream's first read predates the end line and the lock is then free. Tests that read already-ended runs return early, and streams with no end line never reach the re-read. A regression test should write a stream without the end line, read it, then append the end line and release the lock before calling mark_interrupted, and assert the run reads as finished.
