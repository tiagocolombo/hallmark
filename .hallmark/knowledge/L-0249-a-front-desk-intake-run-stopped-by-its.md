---
id: L-0249
kind: rule
scope: ["src/intake.rs"]
lens: operability
source: ["H-0073/F7"]
status: accepted
used: 0
---
# A Front Desk (intake) run stopped by its per-run cap must name the cap key and the hall budget --set command, and must not fall back to a silent single item or be left unretried and unheld.

The intake call path runs metered without an item, so a cap stop there sets no held flag and nothing retries it. With the $0.10 intake default, a planner that costs more per request will stop often. Check that the stop surfaces the cap and that a retry or hold is recorded when the request is kept whole.
