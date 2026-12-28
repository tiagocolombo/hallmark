---
id: L-0203
kind: rule
scope: ["tests/tui.rs"]
lens: correctness
source: ["H-0067/F1"]
status: accepted
used: 0
---
# In-process TUI tests must clear HALL_HEADLESS, HALL_ACTOR and CLAUDECODE in the test process, because a fixer run inherits them and gated flow calls such as ready, retry and drop then fail.

tests/tui.rs calls flow functions and inbox actions in-process, so when the test suite runs inside the fixer's headless gate run, the actor gate refuses them. The one-time daemon_here setup removes these variables before any load. Any new in-process TUI test that calls a gated command needs the same setup, and a failure that appears only inside a fixer run is a sign of this.
