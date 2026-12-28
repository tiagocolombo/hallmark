---
id: L-0146
kind: rule
scope: ["src/commands/merge.rs", "src/commands/now.rs"]
lens: first_principles
source: ["H-0053/F7"]
status: accepted
used: 0
---
# Child items of a split request must not be asked for ship-only fields such as --why and --how, because children never ship and pr_body reads only the shipped item's events.

child_next in src/commands/merge.rs should omit the ship-only arguments for children, as now.rs and hooks.rs already do. Text written for a child's propose-ready is discarded, so asking for it wastes the subagent's effort. This is a nit, but it is checkable against the child next hint.
