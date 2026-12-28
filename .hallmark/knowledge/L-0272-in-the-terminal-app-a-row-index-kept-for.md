---
id: L-0272
kind: rule
scope: ["src/tui/app.rs"]
lens: correctness
source: ["H-0084/F1"]
status: accepted
used: 0
---
# In the terminal app, a row index kept for a view (such as the merge queue's queue_sel) must be re-resolved from the selected item's key on every reload_repo, and clamped when that item has left the list.

A file-watcher reload rewrites the list the stored index points into, so an index that is only moved by key presses drifts away from the item the user acted on. The bug was a queue row highlighting one PR while the item selected underneath was another. Check that reload_repo resets the stored row from the item's identity, and that a removed item clamps to a row whose highlighted item is the one selected.
