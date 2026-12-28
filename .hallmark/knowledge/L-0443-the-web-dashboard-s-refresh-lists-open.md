---
id: L-0443
kind: map
scope: ["src/web/assets/app.js", "src/commands/status.rs"]
lens: correctness
source: ["H-0123"]
status: accepted
used: 0
---
# The web dashboard's refresh lists open items with hall status --open, so bound checkouts do not empty it.

Bare hall status in the main checkout returns the item bound there, with no items list, which left the rail, floor and counts empty after an adopt. The page's shared refresh now calls the --open flag, which skips the bound item and lists every open item. Bare status inside an item's worktree still means that item.
