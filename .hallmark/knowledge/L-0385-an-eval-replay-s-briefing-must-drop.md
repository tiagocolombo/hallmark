---
id: L-0385
kind: rule
scope: ["src/commands/eval.rs", "src/library/briefing.rs"]
lens: first_principles
source: ["H-0105/F2"]
status: accepted
used: 0
---
# An eval replay's briefing must drop learnings sourced from the case item itself, both from scope matches and from search hits.

A learning distilled from a revert names the reverted item as its source, and scope matching on the same files would hand the replayed reviewer the answer the eval is meant to test. Filtering must happen before both the scoped and the search steps, so search hits can only come from the filtered list. Tests should show the source item's learning is absent from the briefing a replay receives.
