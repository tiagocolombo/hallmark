---
id: L-0268
kind: rule
scope: ["src/merger.rs"]
lens: correctness
source: ["H-0083/F11"]
status: accepted
used: 0
---
# In the merger's claim plan, a PR whose wait is on a held, red, stalled or not-yet-moving PR must claim nothing, while a wait on a PR that is moving still claims its own files.

A held PR, a PR with red CI, or a PR waiting on such a PR must not claim its files, because every later PR on those files then stalls behind a person's hold. A wait counts as moving only when the PR it waits for claimed earlier in the dependency-first walk, is being brought back to date, or is on another base. Test it with a held #1 and a dependent #2 on the same file as a green #3: #3 must not wait for #2.
