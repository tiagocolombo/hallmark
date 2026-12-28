---
id: L-0497
kind: rule
scope: ["src/plans.rs", "src/commands/plan.rs"]
lens: correctness
source: ["H-0133/F1"]
status: accepted
used: 0
---
# Each planning run in one plan must save its transcript under its own file name, so a later run never replaces an earlier one.

Saving runs with one timestamp for several runs of the same kind overwrote the decisions transcript when the cutting run was added. A test should count the saved files against the runs made, so that a plan with three runs leaves three files. This applies to any extra planning run added to a plan.
