---
id: L-0244
kind: rule
scope: ["src/config.rs", "docs/configuration.md"]
lens: evidence
source: ["H-0068/F5", "H-0073/F5", "H-0142/F8"]
status: accepted
used: 0
---
# Default budget caps, per run and per item, must sit above what a typical real run costs, so check recorded spend in item journals before setting them.

A per_item default that a normal build of about two dollars already exceeds holds the item for budget before its first review. Before setting or documenting a default, estimate a typical run from weighted tokens, including cache reads and writes, and compare it with the cap. Docs that say a failed run is retried must match what the runner does.
