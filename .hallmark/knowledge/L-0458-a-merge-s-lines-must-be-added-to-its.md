---
id: L-0458
kind: rule
scope: ["src/plans.rs"]
lens: correctness
source: ["H-0127/F8"]
status: accepted
used: 0
---
# A merge's lines must be added to its target's card only after its unknown-wait and cycle checks have passed.

Lines are summed per target as merges are checked, so a merge refused later still uses up room and can make a fitting merge look too large. Settle the refusals first, then add lines. A test should refuse one merge and then check that a second merge fitting exactly at the limit is accepted.
