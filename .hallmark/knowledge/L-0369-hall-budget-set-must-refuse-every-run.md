---
id: L-0369
kind: rule
scope: ["src/commands/budget.rs", "src/budget.rs"]
lens: security_tenancy
source: ["H-0104/F8", "H-0102/F10"]
status: accepted
used: 0
---
# hall budget --set must refuse every run-role alias that shares another role's table, including security, verifier and verify.

resolve_key in the budget command must list each run role that has no table of its own, not only the first one added. When verifier and verify both map to the review budget, a key such as verify.max_usd would otherwise rewrite [budget.review]. A test should refuse each alias by name, so removing one entry from the list fails.
