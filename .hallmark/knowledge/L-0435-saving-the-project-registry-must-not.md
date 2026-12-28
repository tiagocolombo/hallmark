---
id: L-0435
kind: rule
scope: ["src/commands/init.rs", "src/commands/project.rs"]
lens: operability
source: ["H-0120/F10"]
status: accepted
used: 0
---
# Saving the project registry must not overwrite a repos.json that does not parse; it must be kept as a backup first.

A hand-edited file with a syntax error reads as an empty registry, so the next save silently drops every other project. Any write path, including init's registration, must move an unparseable file aside before replacing it. Test a broken file followed by a registration, and check the other entries survive or the backup exists.
