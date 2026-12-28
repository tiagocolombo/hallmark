---
id: L-0206
kind: rule
scope: ["src/commands/doctor.rs"]
lens: correctness
source: ["H-0070/F4", "H-0070/F6", "H-0070/F7"]
status: accepted
used: 0
---
# A hall doctor timeout warning must fire only on a value the user set explicitly, and its suggested fix must not undo another timeout setting the user made, such as a lowered gates_timeout.

Doctor's gates-timeout check reads [budget.review] timeout only when it is explicit, and falls back to the default rather than warning on repos that need no change. The round-3 review found it still flags an explicit 20m review timeout after gates_timeout is lowered, and then suggests raising the review timeout back, which the user did not intend. When a doctor check compares two limits, check both directions: whether it fires on a default, and whether its fix reverses a setting the user chose. This finding was still open at close.
