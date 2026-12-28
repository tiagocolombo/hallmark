---
id: L-0120
kind: rule
scope: ["tests/index_guard.rs"]
lens: correctness
source: ["H-0044"]
status: accepted
used: 0
---
# Tests in tests/index_guard.rs that locate a journal row must match on item ID and a LIKE pattern, not on the exact path spelling, because the Windows CI runner spells the journal path differently and the exact match failed there.

H-0044 round 1 passed on the developer machine, but the Windows CI job failed because the test compared the journal path string exactly. Round 2 changed the lookup to find the row by item ID plus a LIKE pattern, and kept an assertion that exactly one row is updated so the looser match still proves a single write. Apply the same approach to any new index_guard test that searches journal rows by path, and check that a count assertion still pins the row.
