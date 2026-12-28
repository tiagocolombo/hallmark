---
id: L-0485
kind: map
scope: ["src/commands/apply.rs", "src/plans.rs"]
source: ["H-0130"]
status: accepted
used: 0
---
# hall plan apply walks a recorded plan's decisions in order, writes each one under the repo lock, and journals an applied event per decision so a rerun skips finished work.

Each decision creates a backlog item, or merges its scope into a target after the same checks hall new runs, or creates nothing for a duplicate and names the covering item. The per-decision applied events are what let an interrupted apply resume without making an item twice. The web allowlist and the skill reach it only through the plan command's action.
