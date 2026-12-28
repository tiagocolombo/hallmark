---
id: L-0351
kind: rule
scope: ["src/assayer/prompt.rs"]
lens: correctness
source: ["H-0098/F3"]
status: accepted
used: 0
---
# A review-notes skip glob must never remove a path that also matches a sensitive glob.

A slash-free skip pattern matches at any depth, so a skip pattern such as a JSON glob can catch a file under a sensitive directory. The skip test must be skip AND NOT sensitive, applied to the skipped list, the numstat filter and the briefing paths alike. A test should edit a sensitive file that a skip pattern also matches and assert it stays in the review at maximum effort.
