---
id: L-0191
kind: rule
scope: ["src/commands/budget.rs", "tests/config.rs"]
lens: correctness
source: ["H-0073/F1"]
status: accepted
used: 0
---
# Each keyword accepted by hall budget --set (default, off, none) needs a test for every key class it applies to, because a guard on one key class can be widened to another without any test failing.

The round-1 tests covered only review.max_usd with none and default. Removing the default-only guard let daily=default and timeout=default become usage errors without a failing test. Add one case per key class (max_usd, daily, model, timeout) for each keyword that class accepts.
