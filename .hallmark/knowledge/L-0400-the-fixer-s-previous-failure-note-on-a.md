---
id: L-0400
kind: rule
scope: ["src/fixer.rs"]
lens: correctness
source: ["H-0112/F2"]
status: accepted
used: 0
---
# The fixer's previous-failure note on a retry must be dropped once the item is released or retried, with a test for each reset arm.

last_fixer_failure carries the previous attempt's failure reason into the next fixer prompt. It must clear when the item is released or moves on through a retry, otherwise a stale reason from an older attempt is shown again. Each reset arm needs a test that fails when that arm is deleted, and the test must check the section is absent, not only that the earlier reason is present.
