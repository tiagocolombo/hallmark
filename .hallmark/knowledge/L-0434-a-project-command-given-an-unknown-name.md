---
id: L-0434
kind: rule
scope: ["src/commands/project.rs"]
lens: correctness
source: ["H-0120/F8"]
status: accepted
used: 0
---
# A project command given an unknown name must fail with PROJECT_NOT_FOUND before it checks any other condition, such as a taken new name.

rename and remove look up the named entry first. Checking the new name first let a typo'd source name report success when the target name already existed. Test rename with an unknown source onto a taken target, not only onto a free one.
