---
id: L-0469
kind: rule
scope: ["src/backlog.rs"]
lens: correctness
source: ["H-0128/F17", "H-0128/F23"]
status: accepted
used: 0
---
# A PR merged into a branch below it is landed on the base only when the lower item's own PR carried that work into main.

The stacking check must follow a PR merged into another PR's branch to the item that owns that branch, and must not treat it as merged to the base. F23 shows the follow is not enough on its own: when the lower branch later merged to main, its earlier merged pull request may still have landed only on the old branch. Check that the lower item's merge carried this work into the base before reading it as landed, and test that case with a stacked PR merged after the branch below merged.
