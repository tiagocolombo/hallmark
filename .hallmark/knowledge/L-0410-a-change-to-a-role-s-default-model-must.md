---
id: L-0410
kind: rule
scope: ["docs/DESIGN.md", "src/config.rs"]
lens: repo_rules
source: ["H-0109/F23"]
status: accepted
used: 0
---
# A change to a role's default model must update every model table in DESIGN.md, including the Models by role row, as well as the config block.

DESIGN.md can state the same default in two places, and the models table can keep the old model after the config block is updated. Grep DESIGN.md for the role name and the old model when the default changes. Docs have no test, so the check is by reading the rows.
