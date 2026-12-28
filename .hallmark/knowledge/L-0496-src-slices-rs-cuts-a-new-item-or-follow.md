---
id: L-0496
kind: map
scope: ["src/slices.rs", "src/intake.rs"]
source: ["H-0133"]
status: accepted
used: 0
---
# src/slices.rs cuts a new item or follow-up over intake.max_item_lines into ordered slices with one extra Lead run, after the decisions run.

Slicing is chosen from the Lead's own estimate, so no model decides the method. Only stories that are new or follow-up items are considered; duplicates and merges are not sliced, and a story waiting for an answer is skipped. The module checks each slice's size, title, criteria and coverage of the original criteria, and refuses the cut as a whole story on any failure. A reviewer should check the failure path first, since it must leave the story whole with a reason.
