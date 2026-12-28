---
id: L-0164
kind: rule
scope: ["src/sweeper.rs", "tests/sweeper.rs", "src/builder.rs", "tests/builder.rs"]
lens: evidence
source: ["H-0061/F7", "H-0142/F4", "H-0142/F5"]
status: accepted
used: 0
---
# Each guard in a worker's selection filter or claim, such as the sweeper's removal filter or the Builder's buildable checks and lease, needs a test that fails when that guard is deleted.

A test that passes with a guard removed proves nothing about that guard. For the Builder, this means one test that fails if the lease claim is replaced by a read of candidates, and a table test that changes one buildable check at a time, covering adopted items, each Delivery office request and open parts. Check the test by reasoning about each removal.
