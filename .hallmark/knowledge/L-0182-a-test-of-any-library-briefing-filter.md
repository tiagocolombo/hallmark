---
id: L-0182
kind: rule
scope: ["tests/assayer.rs", "src/assayer/prompt.rs", "tests/library.rs"]
lens: evidence
source: ["H-0075/F1", "H-0098/F2"]
status: accepted
used: 0
---
# A test of any Library briefing filter, such as effort scaling or skipped paths, must run through the assayer prompt with learnings in the store.

A briefing filter tested only on the briefing module passes even when the prompt stops calling it. The skipped-paths filter was flagged for exactly this: a test with an empty store could not notice the filter being deleted. The test should seed a learning scoped to the path being skipped and assert that it is absent with the skip section and present without it.
