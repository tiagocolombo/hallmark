---
id: L-0511
kind: rule
scope: ["tests/plan.rs", "src/intake.rs"]
lens: evidence
source: ["H-0136/F3"]
status: accepted
used: 0
---
# Each planning entry point (hall new, hall plan, re-plan) needs a test that asserts the directory its planner runs used.

A test that drives only one entry point does not prove the others read the base checkout, and the fallback path can make both paths look identical. Assert the working directory of each planner run for every entry point that plans. Changing one entry point back to the main checkout should fail a test.
