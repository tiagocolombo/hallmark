---
id: L-0213
kind: rule
scope: ["src/runner.rs"]
lens: correctness
source: ["H-0077/F1", "H-0077"]
status: accepted
used: 0
---
# In ClaudeRunner::exec, a child wait that returns early or fails must never be recorded as a run timeout; only an elapsed deadline counts as Failure::Timeout.

The run's wait loop must treat Ok(None) as 'keep waiting' until the deadline has actually passed, and must record an Err from the wait as Failure::Error naming the wait error. Early wakes happen on Linux when another child process exits (SIGCHLD) while tests run in parallel threads, so the old catch-all arm turned healthy runs into timeouts with durations under the limit. Check that a diff touching the wait match keeps both properties.
