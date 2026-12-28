---
id: L-0248
kind: rule
scope: ["tests/fixer.rs", "src/assayer/checks.rs"]
lens: evidence
source: ["H-0068/F10"]
status: accepted
used: 0
---
# A test of the consecutive-check-failure hold must run a fail, fail, pass sequence through the assayer and assert the item is not held, because a fold-only test cannot catch the assayer writing a hold on a passing run.

The hold decision is made in checks.rs at the point where a check run is recorded, so a test that only folds events misses a deleted !passed guard. Such a deletion turns a passing third run into a checks hold that names no failed gate, and the item then sits in review held. A test of this path should drive the assayer through failures and then a pass, and check the held state afterwards, so reverting the guard makes it fail.
