---
id: L-0116
kind: rule
scope: ["src/commands/wizard.rs"]
lens: evidence
source: ["H-0038/F10"]
status: accepted
used: 0
---
# A regression test for a wizard plan fix must start from a current value that makes the fixed branch run, or it passes without the fix.

The F8 test built the repo notify values from Config::default(), so the desktop value was null and Enter recorded false. That skipped the new block the test was meant to cover, and the test passed without the fix. Before accepting a test of a plan or record branch, check that its fixture produces the change that reaches the branch, for example by setting an explicit current value that differs from the answer.
