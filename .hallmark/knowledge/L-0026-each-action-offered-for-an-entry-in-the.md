---
id: L-0026
kind: rule
scope: ["src/now.rs", "src/hooks.rs", "src/tui/app.rs", "src/tui/ui.rs"]
lens: correctness
source: ["H-0008/F3", "H-0059"]
status: accepted
used: 0
---
# Each action offered for an entry in the now view, the inbox or the terminal app must be valid for that entry's state and kind, checked against the command's own state guard.

Parallel parts that are awaiting the human must offer hall merge, not hall ready, because parts merge into their parent and ready fails with WRONG_STATE. Stuck items must not offer hall watch. In the terminal app, the r, p, g and x keys should be shown and run only in the states their commands accept; a press in any other state should name the keys that do fit, such as g retry, p pull back or x drop, in the status bar. Before adding an action to next, explain() or a key hint, confirm the target command accepts that state by reading its guard.
