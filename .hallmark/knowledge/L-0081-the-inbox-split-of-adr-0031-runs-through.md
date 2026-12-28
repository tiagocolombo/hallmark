---
id: L-0081
kind: map
scope: ["src/index.rs", "src/delivery.rs", "src/ci.rs"]
lens: first_principles
source: ["H-0030"]
status: accepted
used: 0
---
# The inbox split of ADR 0031 runs through three parts: ci.rs records pr_checks with not_started and ended markers, delivery.rs decides per red PR whether the Fixer runs, is declined, or the CI is down, and index.rs turns the results into escalations (ci_failed, ci_down) or notices.

Only development blockers and things only a person can decide are escalations; CI failures on open PRs go to the Delivery office, and CI jobs that never started collapse into one ci_down entry. Stuck items, waiting sessions, merged-PR CI and proposed learnings are notices shown by hall inbox --notices and are never notified. When changing any of these three, check the other two, because each reads the record the previous one writes.
