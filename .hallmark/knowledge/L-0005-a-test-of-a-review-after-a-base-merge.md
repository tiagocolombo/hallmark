---
id: L-0005
kind: rule
scope: ["tests/assayer.rs", "tests/refresh.rs"]
lens: evidence
source: ["H-0023/F4"]
status: accepted
used: 0
---
# A test of a review after a base merge must go through prompt::prepare and assert the whole change, not only approve the resolution with the approval helper.

The c_support::approve helper appends checks and a verdict without running prompt::prepare, so it cannot catch a regression in the merge-base filter that makes the review read S..M and show main's new commits as the change. The test should assert the '## The whole change' heading, that the original and fix markers appear, that the main marker does not, and that the new base sha is used. Treat a refresh test that only uses approve as insufficient coverage.
