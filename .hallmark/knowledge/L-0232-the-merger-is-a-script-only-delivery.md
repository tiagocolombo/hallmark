---
id: L-0232
kind: map
scope: ["src/merger.rs", "src/commands/queue.rs", "src/delivery.rs"]
source: ["H-0080"]
status: accepted
used: 0
---
# The merger is a script-only Delivery worker that merges at most one ready PR per base per tick, and hall queue reports the same verdicts without merging.

src/merger.rs judges each watched PR (closed item, open PR, not delivered, not a part) as ready, waiting, merging, stuck, lit, or behind a rebase, then merges the first ready PR on each base. The tick runs in the daemon between delivery-watch and ci, and it makes no model run. hall queue reuses the same judge with capped fetches and prints the verdicts without merging. The worker is off by default and is configured through the [merge] settings, with lit paths that stay for a person to merge.
