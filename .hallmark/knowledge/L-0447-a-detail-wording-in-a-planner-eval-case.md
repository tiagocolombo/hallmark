---
id: L-0447
kind: rule
scope: ["src/planner_eval/planner.json", "src/planner_eval/**"]
lens: correctness
source: ["H-0124/F5", "H-0124/F7"]
status: accepted
used: 0
---
# A detail wording in a planner-eval case must match the request's own phrasing and must not be a common word.

Detail checks match by substring, so a single common word such as order, from or 0 is met by almost any answer and a lost detail scores as kept. The reverse also happens: a fixed phrase that misses how a correct answer restates the request scores a kept detail as lost. A wording should be a phrase the criterion itself would produce, and a test should show one unrelated answer containing a common word is not counted as kept.
