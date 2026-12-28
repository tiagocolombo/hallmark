---
id: L-0502
kind: rule
scope: ["src/intake.rs", "src/extensions.rs"]
lens: repo_rules
source: ["H-0133/F9"]
status: accepted
used: 0
---
# Every planning model run must read the same planner extension as the decisions run, including any run added for slicing.

Docs say the planner extension is read on every planning run, so a run that skips it breaks that claim without any error. A test should check the extension text reaches the added run's prompt.
