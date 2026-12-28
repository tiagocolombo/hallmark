---
id: L-0264
kind: rule
scope: ["src/assayer/prompt.rs", "src/assayer/review.rs"]
lens: correctness
source: ["H-0082/F7", "H-0082/F12"]
status: accepted
used: 0
---
# A rewrite whose carry was refused (for example by an open major) or whose interdiff is longer than DIFF_MAX must get a full review, never an empty or cut rebase review at low effort.

A same-change rewrite has zero changed lines, so a rebase-review branch keyed only on line count produces a prompt that says the change is approved while showing no changes. A cut interdiff shows '(no changes)' and points at a path that does not exist. Filter out same-change rewrites when routing to a rebase review, and check the interdiff length against DIFF_MAX before choosing it. Pin both with a test that fails when the filter or the length check is removed.
