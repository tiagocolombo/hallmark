---
id: L-0175
kind: rule
scope: ["tests/delivery.rs", "tests/words.rs", "src/delivery.rs", "src/resume.rs", "src/fixer.rs", "src/hooks.rs"]
lens: evidence
source: ["H-0062/F4", "H-0062/F13"]
status: accepted
used: 0
---
# Each surface that receives words needs a test that fails when its words delivery is removed, including the fixer path where hall fixed ran and the run then failed.

The fixer has two paths that mark words delivered: a clean finish and a run that resubmitted and then failed, such as one that never filled its schema. Deleting the delivered-marking call on the failure path leaves every test passing, so the failure path needs its own test where the retry reason is still pending after the run. Pin the old-journal baseline too: an item with no reasons_delivered event must not hand out its whole history. Each mutation of the delivery call should make at least one test fail.
