---
id: L-0372
kind: rule
scope: ["src/assayer/verify.rs"]
lens: correctness
source: ["H-0102/F8"]
status: accepted
used: 0
---
# The verifier must only number and drop findings that the verdict counts as blocking and not pre-existing.

A blocker marked pre_existing does not change the verdict, so sending it to the verifier spends a paid run on nothing and can drop a finding the ledger never counted. The selection used to number findings and the one used to apply rulings must share one predicate (blocks and not pre_existing). A test should show a pre-existing blocker is neither numbered nor dropped.
