---
id: L-0156
kind: rule
scope: ["src/runner.rs", "src/trace.rs"]
lens: correctness
source: ["H-0054/F8"]
status: accepted
used: 0
---
# The runner must take its run-lock sidecar with a blocking lock, not a single try_lock, because a reader's brief check of the same file makes an immediate try_lock fail and leaves the run without its lock.

A reader such as the terminal app's trace poll opens the .lock sidecar to test liveness, which briefly holds the lock. If the runner's first acquisition is a non-blocking try_lock during that instant, the run starts without holding its lock and reads as interrupted for its whole life. Check that open_stream waits for the lock, or retries, rather than giving up on the first WouldBlock. A test should hold the lock from a reader for a moment at run start and assert the run still holds it.
