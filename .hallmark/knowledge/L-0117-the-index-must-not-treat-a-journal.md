---
id: L-0117
kind: rule
scope: ["src/index.rs", "tests/index_guard.rs"]
lens: correctness
source: ["H-0044"]
status: accepted
used: 0
---
# The index must not treat a journal offset as proof that an item row reflects those bytes; a fold that could not parse every line must be marked partial and re-folded by any later build that reads the line.

A hall build that cannot parse some journal lines (for example an older build left running) must not advance the offset past them as if the row were complete. The row stays stale for good otherwise, as H-0038 did when PR #39 merged and it stayed in Delivery. Partial folds should be recorded as incomplete and written only when the new fold reads every line, and a sync should re-fold any row whose mark is missing, mismatched, or partial. To check a change, confirm that a skipped line leaves the row marked incomplete and that a build which reads the line repairs it.
