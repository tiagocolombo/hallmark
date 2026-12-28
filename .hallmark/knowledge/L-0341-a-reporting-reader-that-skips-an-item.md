---
id: L-0341
kind: rule
scope: ["src/commands/stats.rs"]
lens: operability
source: ["H-0096/F5"]
status: accepted
used: 0
---
# A reporting reader that skips an item with an unreadable journal must name that item in its reply and text, not drop it silently.

Aggregate counts that quietly omit a corrupt journal come out low with nothing to say so, which is the worst case for numbers used to compare reviewer changes. The reply should carry the list of unreadable items, and the text output should say the numbers are incomplete. Tests can check the render, but the push into the list needs a corrupt journal to exercise.
