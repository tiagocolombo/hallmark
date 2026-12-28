---
id: L-0317
kind: rule
scope: ["src/hooks.rs"]
lens: security_tenancy
source: ["H-0092/F1"]
status: accepted
used: 0
---
# The edit hook must not return an explicit allow for Edit or Write in a headless run, so acceptEdits cannot write into a sibling item's worktree.

check_edit answers allow for a file inside a live item's worktree whenever the session accepts edits. A fixer or dev run with acceptEdits can then write into another item's checkout. When HALL_HEADLESS is set, the hook should withhold that allow and let Claude Code's own acceptEdits scope refuse writes outside the session's directory. A test should show that a headless session cannot edit a second item's worktree through the hook.
