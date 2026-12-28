---
id: L-0498
kind: rule
scope: ["src/slices.rs", "src/intake.rs"]
lens: operability
source: ["H-0133/F2"]
status: accepted
used: 0
---
# A failed extra planning run must leave a reason that names only the real cause and the setting to raise, never a re-run of the plan.

Advice to run the plan again creates a second plan of the same stories, because the first plan is already recorded. Check each failure kind (error, timeout, cost cap, usage limit, replan) in the test, and check that no wording points at re-running the plan.
