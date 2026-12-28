---
id: L-0267
kind: rule
scope: ["docs/configuration.md", "README.md", "docs/design.html"]
lens: repo_rules
source: ["H-0068/F13"]
status: accepted
used: 0
---
# Docs that describe the consecutive check-failure count must say only releasing a checks hold resets it, not any hall retry.

The fold resets Item.check_failures only when the released hold is of kind checks; a budget hold released by hall retry keeps the count. Prose such as 'any hall retry restarts the failed-check count' contradicts the fold and the unit test that pins the budget-release case. When a change touches the check-failure reset wording, compare the doc sentence against the reset condition in src/event.rs, and against the budget-release test.
