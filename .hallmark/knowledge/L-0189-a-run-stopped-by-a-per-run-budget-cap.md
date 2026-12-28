---
id: L-0189
kind: rule
scope: ["src/runner.rs"]
lens: operability
source: ["H-0073/F2", "H-0073/F3"]
status: accepted
used: 0
---
# A run stopped by a per-run budget cap must produce a hold reason that names the cap's config table and key, its amount, and the hall budget --set command that raises it.

The table in the hold reason must be the one the config reads, such as [budget.review] and [budget.fix], not the run role name. A repo on default settings hits the cap silently otherwise, and the user is told to set a table the config ignores. Test the reason text for each role that has a cap, not only the reviewer.
