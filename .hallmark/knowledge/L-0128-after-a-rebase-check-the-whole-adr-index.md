---
id: L-0128
kind: rule
scope: ["docs/decisions/**"]
lens: repo_rules
source: ["H-0046/F3", "H-0061/F6", "H-0054/F10", "H-0062", "H-0099/F9", "H-0113/F4", "H-0113/F7"]
status: accepted
used: 0
---
# After a rebase, check the whole ADR index for duplicate numbers as well as order, and renumber your ADR when main has taken its number.

A rebase can leave two ADR files or two index rows with the same number, which is worse than a misordered row because references by number become ambiguous. When main has claimed the number meanwhile, give your ADR the next free number and update its index row, its file name and title, and every link that cites it. Check the file listing and the index together, since either can show the collision alone.
