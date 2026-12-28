---
id: L-0353
kind: map
scope: ["src/findings.rs", "src/assayer/prompt.rs"]
lens: correctness
source: ["H-0098"]
status: accepted
used: 0
---
# The review nit cap is enforced in the findings ledger, which keeps the first max_nits nits in the reviewer's order and reports the rest as dropped.

The prompt tells the reviewer the nit cap, but Ledger::judge is what enforces it, so a reviewer that ignores the instruction still cannot add nits past the limit. Because the kept nits are the first N in the order the reviewer gives them, the skill must tell the reviewer to list the most useful nits first. The count of dropped nits appears in the review report.
