---
id: L-0423
kind: rule
scope: ["src/web/assets/app.js"]
lens: correctness
source: ["H-0116/F1"]
status: accepted
used: 0
---
# A web column for shipped items with an open PR must use the delivery watch test, not closed state alone.

Closed child parts and items shipped without a /pull/ URL never get a delivered outcome, so a column keyed only on closed state either shows them wrongly or drops them. Use the watched flag that delivery::is_watched sets, which requires no parent, not delivered, and a PR URL. Check each new column against the states an item can reach, not only the common path.
