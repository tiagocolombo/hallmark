---
id: L-0251
kind: rule
scope: ["src/delivery.rs", "src/fixer.rs", "src/words.rs", "src/builder.rs"]
lens: correctness
source: ["H-0062/F20", "H-0142/F7"]
status: accepted
used: 0
---
# A rebase, fix, Delivery or Builder run that returns without a result, or without proposing, must leave the person's words pending so the retry still gets them.

A Builder run that finishes without hall propose-ready counts as a failure, so its words must stay pending for the retry. Marking words delivered when the run merely finishes hands the reviewer's retry a prompt with the failure and not the reason. Test that the words are still pending after a run that did not propose.
