---
id: L-0192
kind: rule
scope: ["src/event.rs", "src/assayer/checks.rs", "tests/fixer.rs"]
lens: correctness
source: ["H-0068/F1", "H-0068/F10"]
status: accepted
used: 0
---
# The consecutive check-failure counter must reset on a passing check, on hall ready, and on releasing a checks hold, and must survive a budget hold.

The check_failures count in src/event.rs is meant to count failures in a row, so any change to it must keep all three reset points and the budget-hold carry-over. Pin each one with its own fold assertion, because a single mixed test lets a mutation that drops one reset pass unnoticed. The max_check_failures = 0 case (never hold) also needs its own test, since it is a separate guard in src/assayer/checks.rs. Also test through the assayer that fail, fail, pass leaves the item unheld, because the pass event must reset the count in the same transaction as the hold decision; a fold-only test does not reach the hold check at src/assayer/checks.rs.
