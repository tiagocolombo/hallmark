---
id: L-0493
kind: rule
scope: ["src/replan.rs", "src/intake.rs"]
lens: correctness
source: ["H-0131/F3"]
status: accepted
used: 0
---
# A re-plan given a free-text answer must also receive the question's lettered options, because a fresh planning session cannot map a letter it was never shown.

When a person answers a plan question in their own words, the planner run is a new session that sees only the question text and the answer. Passing the options alongside the free-text answer keeps a lettered answer meaningful and lets the planner see what was chosen. A test should check that the options text reaches the planner prompt.
