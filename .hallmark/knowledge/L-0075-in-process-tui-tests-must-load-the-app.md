---
id: L-0075
kind: rule
scope: ["tests/tui.rs"]
lens: correctness
source: ["H-0031"]
status: accepted
used: 0
---
# In-process TUI tests must load the App under a private HALL_HOME with the daemon lock held, never the machine's real daemon state.

App::load in the TUI tests reads the daemon lock and state from HALL_HOME, so without a private home the 'now' line flips between 'the daemon picks it up' and 'the daemon isn't running' depending on the machine. The in-process tests should set HALL_HOME once to a private directory and hold a daemon lock there, through the shared daemon_here() helper that every App::load call uses. A new App::load call in tests/tui.rs that bypasses that helper, or a snapshot that depends on live daemon state, is the regression to flag.
