---
id: L-0310
kind: rule
scope: ["src/tui/app.rs"]
lens: correctness
source: ["H-0091/F1"]
status: accepted
used: 0
---
# A terminal-app key that acts on a row must take the row from the view it was pressed in, not the board's selection.

In the terminal app, a key such as n in History was resolving the item from the board's selected index, so moving the History cursor did nothing and the wrong item's page could open. When adding or reviewing a key that opens or acts on an item, check which view is active and read that view's own selection. A test must move the view's cursor away from the board selection before pressing the key.
