---
id: L-0459
kind: rule
scope: ["src/plans.rs"]
lens: correctness
source: ["H-0127/F9"]
status: accepted
used: 0
---
# Breaking a plan's cycle must drop only the waits that lead back into the loop, not every wait of its members.

A story in a loop may also wait for stories outside it, and those waits are still needed. A test should include a member with an unrelated wait and check that the wait survives the break, and that the reply says a wait was dropped.
