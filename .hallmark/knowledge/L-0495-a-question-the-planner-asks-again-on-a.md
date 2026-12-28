---
id: L-0495
kind: rule
scope: ["src/intake.rs"]
lens: correctness
source: ["H-0131/F9"]
status: accepted
used: 0
---
# A question the planner asks again on a re-plan must be named in the reply's changed list, never dropped by a filter, since an unnamed question leaves a plan held for nobody to answer.

A filter that discards a re-asked question with no line in the reply makes the plan look settled while its held stories still wait. Apply then makes items with no criteria. The test should remove the filter and fail, and the question constructor should have its own unit test.
