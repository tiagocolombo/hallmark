---
id: L-0118
kind: map
scope: ["src/index.rs", "tests/index_guard.rs"]
lens: correctness
source: ["H-0044"]
status: accepted
used: 0
---
# src/index.rs keeps a per-item folds table recording the journal offset, event count and completeness each item row was folded at, and sync compares these marks to decide what to re-fold.

Each item row in the SQLite index has a matching fold mark giving the journal offset it was folded at, the number of events it wrote, and whether every line parsed. A sync re-folds rows whose mark is missing or no longer matches the journal, and redoes partial folds, but writes a partial result only if it is the complete fold. Tests for this live in tests/index_guard.rs, and ADR 0035 (docs/decisions/0035-index-fold-marks.md) describes the design, with ADR 0032 amended by it.
