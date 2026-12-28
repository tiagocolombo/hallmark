---
id: L-0150
kind: rule
scope: ["src/trace.rs", "src/commands/trace.rs", "src/tui/**"]
lens: correctness
source: ["H-0054/F1"]
status: accepted
used: 0
---
# A run's resume command may add cd into its recorded folder only when that folder still exists as a directory, because reviewer checkouts are removed after each attempt while the stream still names them as cwd.

Review::run removes the ../app-review-<item> worktree after every attempt, but the stream's init line keeps the cwd, so trace --open, the now block, the export and the TUI would offer a cd into a deleted directory. RunInfo::resume_command should check that the cwd is a directory and otherwise give a plain claude --resume <session id>. Check this on any new surface that prints a resume line.
