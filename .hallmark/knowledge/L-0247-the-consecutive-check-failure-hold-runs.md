---
id: L-0247
kind: map
scope: ["src/event.rs", "src/assayer/checks.rs", "src/budget.rs"]
lens: correctness
source: ["H-0068"]
status: accepted
used: 0
---
# The consecutive check-failure hold runs through Item.check_failures, which event.rs folds, and assayer/checks.rs writes the checks hold once max_check_failures is reached.

The fold in event.rs counts check_failures in a row: a failed checks event adds one, and a passing checks event, a Ready event, or releasing a checks hold resets it to zero. The assayer in checks.rs reads the count inside the same transaction that records the new checks event, and writes a held event of kind checks when the count reaches max_check_failures, with max 0 disabling the hold. The per-item and daily caps in budget.rs are separate and do not touch this counter, though a budget hold leaves it intact.
