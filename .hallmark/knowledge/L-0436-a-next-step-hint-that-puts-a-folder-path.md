---
id: L-0436
kind: rule
scope: ["src/commands/**", "src/index.rs"]
lens: correctness
source: ["H-0120/F6", "H-0131/F14", "H-0131/F27"]
status: accepted
used: 0
---
# A next-step hint that puts a folder path, project name, free-text answer or default into a command must quote it with shell_quote, so the suggested command runs as one argument.

The rule is not limited to project.rs: plan questions, the inbox, the notifications and hall answer all suggest commands that carry a person's words. A multi-word default or option label interpolated unquoted splits into several arguments and fails with USAGE. Check every hint site that interpolates a value, and tell a fix by running or asserting the quoted form of the suggested command.
