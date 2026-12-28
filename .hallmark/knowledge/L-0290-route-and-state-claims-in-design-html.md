---
id: L-0290
kind: rule
scope: ["docs/design.html", "docs/DESIGN.md", "docs/how-it-works.md"]
lens: repo_rules
source: ["H-0086/F3", "H-0086/F5"]
status: accepted
used: 0
---
# Route and state claims in design.html must match the code: red CI goes back to development for a Delivery office dev run, and a Closed item is in History at once.

The design.html prose and journey routes were written from an older model in which a Repair Shop fixer took red CI, and in which Closed waited for the PR to merge. Before the page says where an item goes or what state it is in, check src/delivery.rs (fix_ci, dev_run) and src/item.rs (Closed is terminal) and make the page agree with DESIGN.md in the same change.
