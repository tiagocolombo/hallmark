---
id: L-0503
kind: rule
scope: ["src/commands/new.rs"]
lens: correctness
source: ["H-0134/F3"]
status: accepted
used: 0
---
# Book planning cost on the item before any early return in hall new, so a blocked Lead run still records the Product Manager's cost.

In hall new, a Product Manager run can succeed while the Lead run is blocked by a cap, and the plan then returns before the item's planning cost is booked. Book the cost before the check on whether any planner ran, and reload the item there. A test should let only the Product Manager run and expect its cost on the item.
