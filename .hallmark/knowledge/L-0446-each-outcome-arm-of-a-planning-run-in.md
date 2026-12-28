---
id: L-0446
kind: rule
scope: ["src/planner_eval/**", "src/intake.rs"]
lens: evidence
source: ["H-0124/F2", "H-0124/F3"]
status: accepted
used: 0
---
# Each outcome arm of a planning run in the planner eval needs its own test that fails when that arm is reverted.

The planner eval has separate branches for a budget cap reached by the Product Manager, a cap reached by the Lead, and a failed Lead run. A single test of one arm lets the others be reverted unnoticed, for example replacing a cap-stop return with a plain return still passes when the reason text is not asserted. Each arm should assert the cap or failure named in the case's reason, and the count of runs made.
