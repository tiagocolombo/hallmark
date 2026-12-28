---
id: L-0448
kind: map
scope: ["src/planner_eval/**", "src/intake.rs", "src/commands/eval.rs"]
source: ["H-0124", "H-0135"]
status: accepted
used: 0
---
# The planner eval with --list plans each case through the hall plan list path and scores the method used, not only the answers.

Without --list, hall eval --role pm plans each embedded case through intake's single-request planning in a temporary made-up project and scores the answers in code. With --list it runs the same list path hall plan uses, with a board and limits, and scores the method the planner chose (question, slices or direct) against the case label. A case whose labelled method is not built yet is not scored on that method, and the request type stays listed as not answered.
