---
id: L-0070
kind: rule
scope: ["src/hooks.rs"]
lens: security_tenancy
source: ["H-0028/F6"]
status: accepted
used: 0
---
# The free-path commit check must list untracked files with the top-level pathspec, so files the same git add -A stages from another directory are checked too.

The check runs before the command, so a listing limited to the current directory or to changed tracked files misses an untracked draft that the command then stages and commits. Using the whole-checkout pathspec makes the check see the files a staging-all command will pick up. A test should cover an untracked non-free file staged from a free directory.
