---
id: L-0259
kind: map
scope: ["src/assayer/rebased.rs", "src/assayer/review.rs", "src/assayer/prompt.rs"]
lens: correctness
source: ["H-0082"]
status: accepted
used: 0
---
# A rebase of a hallmarked commit is routed three ways: carry the approval, review only the difference from the approved change, or give a full review, and rebased.rs computes that comparison.

rebased.rs diffs the approved patch against the rewritten patch file by file. review.rs then either carries the hallmark (identical change, no open major), requests a rebase review of the interdiff (up to 100 lines), or falls back to a full review. prompt.rs renders the interdiff and picks effort, with max when a sensitive path is in the difference. Check all three routes when the comparison or its thresholds change.
