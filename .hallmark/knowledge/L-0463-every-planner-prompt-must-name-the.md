---
id: L-0463
kind: rule
scope: ["src/intake.rs"]
lens: correctness
source: ["H-0127/F5", "H-0127/F13"]
status: accepted
used: 0
---
# Every planner prompt must name the project, and must leave out the 'not Hallmark' clause when the project is Hallmark itself.

The Product Manager and Lead prompts in hall new and hall plan name the project so that 'we' refers to it. In Hallmark's own repository the project is Hallmark, so the exception clause must go there. A test should check the project name and sentence in all four prompts, and check the Hallmark case separately.
