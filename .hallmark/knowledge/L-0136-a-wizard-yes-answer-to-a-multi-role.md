---
id: L-0136
kind: rule
scope: ["src/commands/wizard.rs"]
lens: correctness
source: ["H-0052/F2"]
status: accepted
used: 0
---
# A wizard yes answer to a multi-role extension question must record the full role list, not compare a boolean on-state to the answer.

The extensions question in the wizard is asked for all roles at once, but when a repo already enables the extension for only some roles, the on flag is already true, so a yes answer equals the on state and nothing is written. The fix is to compare the full role set against the stored list and write the complete set when they differ. A test should start from a partly enabled list and answer yes to all roles.
