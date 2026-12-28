---
id: L-0460
kind: rule
scope: ["src/commands/plan.rs"]
lens: correctness
source: ["H-0127/F10"]
status: accepted
used: 0
---
# hall plan must refuse a plan ID mixed with other arguments, or several IDs, as a usage error before any model run starts.

Only a single ID is shown; anything else is read as requests, which pays for two model runs and records a plan no command can remove. A test should pass two IDs and the apply form, and check that no run starts and the next step names a real plan ID.
