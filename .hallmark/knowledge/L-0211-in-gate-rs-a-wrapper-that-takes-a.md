---
id: L-0211
kind: rule
scope: ["src/gate.rs"]
lens: correctness
source: ["H-0066/F5", "H-0066/F7"]
status: accepted
used: 0
---
# In gate.rs, a wrapper that takes a command string must parse that string as a command, not skip it as an option value.

When a change touches wrapper handling, test that the command inside each string form is found, including small variants of each shape.
