---
id: L-0166
kind: rule
scope: ["src/item.rs", "src/event.rs", "src/config.rs"]
lens: repo_rules
source: ["H-0063/F1", "H-0063/F2"]
status: accepted
used: 0
---
# When the update lease rule changes, the doc comments on pr_head in Item, Event::Reopened/Shipped and the config update template are emitted by hall schema and must be rewritten in the same change.

Those doc comments are the text agents and users read from hall schema, and they state the lease rule independently of the code and of docs/configuration.md. Reviews found the schema text still saying an update replaces exactly the recorded pr_head after the code began leasing on the hallmarked remote head. Check each pr_head description against the lease code and against ADR text whenever the lease changes.
