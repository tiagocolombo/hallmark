---
id: L-0365
kind: rule
scope: ["src/assayer/review.rs", "src/assayer/mod.rs"]
lens: correctness
source: ["H-0104/F2"]
status: accepted
used: 0
---
# A review step that runs more than one reviewer must renew the assay lease before each run, not only before the first.

The assay lease's time to live is sized for one reviewer run, so a second run after it, such as the security pass, can outlive the lease and let another assayer claim the same item. Renew the lease right before each run in the step. A test should expire the lease during the first run and check it is renewed before the second.
