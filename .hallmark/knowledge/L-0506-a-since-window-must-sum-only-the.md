---
id: L-0506
kind: rule
scope: ["src/commands/status.rs"]
lens: correctness
source: ["H-0134/F6"]
status: accepted
used: 0
---
# A --since window must sum only the planning cost events inside it, not the item's full planning cost.

hall usage --item with --since limits its rows and total to the window, so planning cost from before the window must not be added. Test with an event that falls outside the window and a short wait, so the filter is shown to be needed.
