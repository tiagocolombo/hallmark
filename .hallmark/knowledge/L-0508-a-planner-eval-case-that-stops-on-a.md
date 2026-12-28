---
id: L-0508
kind: rule
scope: ["src/planner_eval/**", "src/commands/eval.rs"]
lens: operability
source: ["H-0135/F5"]
status: accepted
used: 0
---
# A planner-eval case that stops on a limit or cap must not tell the person to run hall plan again.

An eval plans made-up requests, so there is no real plan to redo and the advice is wrong. The stop reason for a list-mode case should carry only the bare reason (rate limit, cap, timeout). Check that no reason string in the eval path names hall plan, and that the rate-limit and cap tests assert its absence.
