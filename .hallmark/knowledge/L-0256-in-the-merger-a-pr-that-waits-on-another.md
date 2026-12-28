---
id: L-0256
kind: rule
scope: ["src/merger.rs"]
lens: correctness
source: ["H-0083/F8", "H-0083/F9", "H-0083/F11"]
status: accepted
used: 0
---
# In the merger, a PR that waits on another PR still claims its own files only when that PR is moving; a wait on a stalled PR claims nothing.

The claim walk must count a wait on a reopened in-flight item and on an earlier claim, but not a wait on a held or stalled PR. Otherwise a later PR on the same file jumps the queue and is rebased twice. How to tell: a test where the earlier PR is held and a dependent PR shares its file must show the later PR merging or being rebased once, not waiting.
