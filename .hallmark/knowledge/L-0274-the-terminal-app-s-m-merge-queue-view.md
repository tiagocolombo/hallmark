---
id: L-0274
kind: map
scope: ["src/tui/app.rs", "src/tui/data.rs", "src/tui/ui.rs", "src/merger.rs"]
source: ["H-0084"]
status: accepted
used: 0
---
# The terminal app's m merge-queue view renders the plan that each merger pass writes to merger.json, is offered only while [merge] mode is auto, and keeps its own queue_sel separate from the board's selected item.

The view is the in-app counterpart of hall queue, so it shows the same verdicts the merger writes, and an empty plan means no PR is queued. Because the plan is rewritten on every merger pass and reloaded by the file watcher, the view's row can move under the user. Check the mode gate and the reload path together when changing either.
