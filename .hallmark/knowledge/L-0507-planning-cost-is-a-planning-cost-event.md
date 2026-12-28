---
id: L-0507
kind: map
scope: ["src/event.rs", "src/plans.rs", "src/commands/new.rs", "src/commands/apply.rs"]
lens: first_principles
source: ["H-0134"]
status: accepted
used: 0
---
# Planning cost is a planning_cost event on each item, booked from the planning runs' spend, which stays in the repo journal so totals do not count it twice.

hall new books the whole planning cost to the item it creates or extends, and hall plan apply books each decision an equal share, with shares recomputed on re-plan. Status, usage --item and the web Usage tab show the planning cost beside the item's own usage, and the totals never include it. Items with no planning run show nothing.
