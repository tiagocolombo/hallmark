---
id: L-0515
kind: rule
scope: ["src/index.rs", "src/notify/mod.rs", "src/tui/data.rs"]
lens: first_principles
source: ["H-0138/F4"]
status: accepted
used: 0
---
# Times compared as text in SQLite must be written by the one rfc3339 helper in src/index.rs, not spelled out in each query.

The index compares timestamps as text, so they must all carry the same +00:00 offset form the helper produces. Queries that build the format themselves can drift from it if the helper ever changes. When a change touches a timestamp bound in a query, check that it goes through the helper, and that the offset form matches.
