---
id: L-0080
kind: rule
scope: ["src/index.rs", "src/ci.rs"]
lens: correctness
source: ["H-0030/F6", "H-0030/F11", "H-0030/F3"]
status: accepted
used: 0
---
# Index filters that skip delivered items must not drop the merged-with-red-checks notice or an outage that still needs a green re-run, because the delivery watch can mark a PR delivered before the CI watch records ended.

ci::watched excludes delivered items, so a PR that merges with red checks may never get an ended marker when the delivery watch wins the race. A continue on delivered in index.rs then silently removes the 'merged with red checks is a failure on the base branch' notice, and a stale 'CI failed' notice can persist when a red PR auto-merges after a green re-run. Verify that ci::watched keeps a delivered item whose last record is red and has neither ended nor not_started, so the next tick records either the pass or ended, and that a later green re-run clears ci_down for any delivered PR.
