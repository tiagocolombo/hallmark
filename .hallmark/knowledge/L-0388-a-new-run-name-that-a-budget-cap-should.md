---
id: L-0388
kind: rule
scope: ["src/budget.rs"]
lens: correctness
source: ["H-0105/F4"]
status: accepted
used: 0
---
# A new run name that a budget cap should govern must get its own arm in budget role_of, and a test must assert that arm.

role_of maps run names to config tables such as the review room's. Without an arm, a new run name silently skips the daily and per-run caps, and no hint or limit fires. The roles_map_to_config_tables test should assert the new name's role so deleting the arm fails the suite.
