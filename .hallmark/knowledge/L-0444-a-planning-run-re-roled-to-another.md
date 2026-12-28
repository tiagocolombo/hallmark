---
id: L-0444
kind: rule
scope: ["src/intake.rs", "src/planner_eval/**", "src/budget.rs"]
lens: correctness
source: ["H-0124/F1"]
status: accepted
used: 0
---
# A planning run re-roled to another budget role must take its cap check and its booked room from the same role mapping.

When a planning run is given a book_to role (the planner eval books to eval), the room it is booked to must be derived from budget::role_of of that role, the same mapping the cap check uses. Setting only the role while the room stays at the Front Desk checks one cap and spends another, so a tight review cap is never enforced. To tell, set a small cap on the review room with nothing spent there, run the eval, and confirm the run is held there and the spend appears under that room.
