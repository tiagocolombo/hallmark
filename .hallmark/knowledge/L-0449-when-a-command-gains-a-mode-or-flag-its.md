---
id: L-0449
kind: rule
scope: ["docs/DESIGN.md"]
lens: repo_rules
source: ["H-0124/F6"]
status: accepted
used: 0
---
# When a command gains a mode or flag, its row in the DESIGN.md command table must list the new flags and the new mode.

A row that still describes only the old behaviour, such as the reviewer eval for hall eval, tells a reader the new mode does not exist. Check the row against the command's flags in src/cli.rs and the new mode's own row when the mode is a separate use. No test pins this prose, so it is checked by reading.
