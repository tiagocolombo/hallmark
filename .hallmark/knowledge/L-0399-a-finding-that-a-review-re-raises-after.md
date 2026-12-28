---
id: L-0399
kind: rule
scope: ["src/findings.rs"]
lens: correctness
source: ["H-0112/F1"]
status: accepted
used: 0
---
# A finding that a review re-raises after a fixer claim must drop back to unclaimed, and a test must pin that reset.

The fold in findings.rs tracks whether a claimed-fixed finding has been seen by a review, through claimed_reviewed. If the reviewer keeps the finding open and the fixer claims it again, the flag must reset so the next prompt shows it as pending again. Test this by claiming, reviewing, then re-claiming, and assert the flag is false after the second claim; a test that only claims once before any review passes with the reset deleted.
