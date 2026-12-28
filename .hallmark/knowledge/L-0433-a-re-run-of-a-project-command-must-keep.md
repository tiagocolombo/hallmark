---
id: L-0433
kind: rule
scope: ["src/commands/project.rs"]
lens: correctness
source: ["H-0120/F3", "H-0120/F5"]
status: accepted
used: 0
---
# A re-run of a project command must keep the stored autopilot, memory and name, and must check the folder still exists before reporting it as already done.

Re-running hall project add or new must be idempotent without resetting fields the person set earlier. A registry entry whose folder was deleted must not be reported as already so, because the next step it names points at nothing. Test a re-run after a non-default autopilot was set, and a re-run after the folder was removed.
