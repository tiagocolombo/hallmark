---
id: L-0212
kind: map
scope: ["src/gate.rs", "src/hooks.rs"]
lens: correctness
source: ["H-0066"]
status: accepted
used: 0
---
# src/gate.rs parses a shell command into ops and suspects: inspect and segment split it, wrapper_len strips wrappers, shell recurses on -c bodies up to MAX_DEPTH, and command dispatches by program.

The push guard in hooks.rs calls gate.rs, which returns a push op when it recognises a push and a suspect when it cannot read the command. The strict push_guard in item worktrees denies any suspect, so every fallback in the parser must record a suspect. The cargo special case reads only the first word after the subcommand, except for xtask, make and run, which are read in full. The walk carries the current directory, and check_push compares it with the repo.
