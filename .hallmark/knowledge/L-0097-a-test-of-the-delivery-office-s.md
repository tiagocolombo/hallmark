---
id: L-0097
kind: rule
scope: ["tests/delivery.rs", "src/delivery.rs"]
lens: evidence
source: ["H-0040/F1"]
status: accepted
used: 0
---
# A test of the Delivery office's delivered-once guard must leave the item looking watched after delivery, such as a stale index row still undelivered while the journal has delivered.

The guard in the delivery read path that skips an item already recorded delivered only matters when the item still reaches it. If the test forgets the item from the index, every later pass is idle and the guard can be removed without any test failing. Build the fixture so the item stays a watch candidate after delivery, either by keeping an index row that shows it undelivered or by using item JSON without the delivered field, and assert that no second delivered event is appended.
