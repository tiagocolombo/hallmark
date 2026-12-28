---
id: L-0331
kind: rule
scope: ["docs/install.md", "docs/DESIGN.md", "docs/decisions/0054-child-processes-without-a-console-window.md"]
lens: repo_rules
source: ["H-0093/F3"]
status: accepted
used: 0
---
# A doc claim that hall shows no console window must name the start path, because the --at-login Task Scheduler daemon runs hall.exe without DETACHED_PROCESS and gets one visible window.

A daemon started by hall daemon start is detached and has no console, but the --at-login task launches hall.exe directly and Windows gives it a visible console that its children share. Docs and ADR 0054 must limit the no-window claim to the detached start and describe the --at-login window, not state it for every daemon. Check this wording whenever the daemon start paths or the console docs change.
