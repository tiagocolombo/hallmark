---
id: L-0362
kind: rule
scope: ["src/tui/ui.rs"]
lens: correctness
source: ["H-0099/F3"]
status: accepted
used: 0
---
# A terminal table's severity column must fit its longest label with the mark, or the mark is cut off silently.

ratatui cuts a cell at its fixed width without warning, so a marked label like 'blocker (pre-existing)' reads as 'blocker' in a 7-cell column. When a label gets a new suffix, widen the column or shorten the mark, then check the snapshot text includes the full mark. A TUI test should assert the marked text and not only the row.
