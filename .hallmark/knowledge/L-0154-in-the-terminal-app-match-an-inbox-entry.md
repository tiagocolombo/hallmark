---
id: L-0154
kind: rule
scope: ["src/tui/ui.rs"]
lens: correctness
source: ["H-0059/F1"]
status: accepted
used: 0
---
# In the terminal app, match an inbox entry to its item by the entry's own key, never by the pair of kind and item ID, because one item can hold several open entries of the same kind.

Two open questions on one item share kind and item ID, so a lookup on (kind, item) returns the first entry's why and evidence under both lines. Pane text for an inbox entry must come from that entry's own detail. Check this whenever the board or item pane pulls evidence, options or reasons for a list of entries. A test with two same-kind entries on one item would catch it.
