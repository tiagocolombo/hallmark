---
id: L-0431
kind: rule
scope: ["plugin/skills/hallmark-setup/SKILL.md"]
lens: correctness
source: ["H-0118/F3"]
status: accepted
used: 0
---
# A setup skill that finds a toolchain must resolve symlinks with realpath before choosing a directory to allow.

Shims and version managers often link a command to a binary in another folder, such as mise shims pointing at ~/.local/bin/mise. Allowing only the shim's folder leaves the real binary unreadable, so the run still fails. The check should follow the link to the real path and name that directory.
