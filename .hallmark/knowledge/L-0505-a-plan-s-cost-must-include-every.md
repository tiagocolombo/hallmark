---
id: L-0505
kind: rule
scope: ["src/plans.rs", "src/replan.rs"]
lens: correctness
source: ["H-0134/F1", "H-0134/F5"]
status: accepted
used: 0
---
# A plan's cost must include every planning-again try, failed ones too, and shares already booked must not move on re-plan.

When a plan is partly applied and planned again, the shares of decisions already booked must stay as booked, and the rest of the cost is split over the other decisions. A failed try at planning again still spent money, so its cost must be journaled and added to the plan's cost. Test both: a partial apply followed by a re-plan, and a re-plan whose Lead step fails.
