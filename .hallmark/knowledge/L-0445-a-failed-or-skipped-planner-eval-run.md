---
id: L-0445
kind: rule
scope: ["src/planner_eval/**", "src/intake.rs"]
lens: correctness
source: ["H-0124/F3"]
status: accepted
used: 0
---
# A failed or skipped planner-eval run must be reported in its case and never scored from a fallback decision.

When the Lead run in the planner eval fails, the planning code falls back to a single new-item plan, and that fallback must not reach scoring, or every case labelled new counts as a right decision. A Product Manager or Lead run that is skipped by the cap must likewise end its case with the reason and leave the score empty. Tell it by checking that the case has no score, that the failure reason is shown, and that the next case still runs.
