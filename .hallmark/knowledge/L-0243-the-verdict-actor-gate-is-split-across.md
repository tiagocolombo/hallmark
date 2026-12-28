---
id: L-0243
kind: map
scope: ["src/repo.rs", "src/commands/review.rs", "src/assayer/verdict.rs"]
lens: correctness
source: ["H-0067"]
status: accepted
used: 0
---
# The verdict actor gate is split across repo.rs (actor() from HALL_ACTOR then CLAUDECODE, headless() from HALL_HEADLESS), review.rs (refuses by actor), and verdict.rs (override_by decides the human-override label).

actor() lets HALL_ACTOR win over CLAUDECODE, so an agent can name itself you or assayer, which is why the gate is a guardrail. The refusal in review.rs decides who may record; override_by in verdict.rs decides whether the record calls it a human override, and only you gets that label. Changes to either side need to be checked against the other, and the export and PR comment read the same label.
