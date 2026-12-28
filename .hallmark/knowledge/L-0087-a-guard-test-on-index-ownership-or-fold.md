---
id: L-0087
kind: rule
scope: ["tests/index_guard.rs"]
lens: evidence
source: ["H-0034/F6", "H-0044/F2"]
status: accepted
used: 0
---
# A guard test on index ownership or fold completeness must prove the sync, rebuild or skip path actually ran, since assertions on row state pass trivially when the code under test returns early or rewrites the same value.

hall drop appends to the journal but does not sync the index, and reindex returns early under a newer owner, so asserting that a row is still development proves nothing about upsert_item_merged. The same holds for a partial fold that a build must skip: a second status --all that leaves the row dropped passes whether the write was skipped or redone, so the test must check the effect directly, such as the advanced offset, the folds mark, or the items_stale marker. Verify this on the next change to tests/index_guard.rs; H-0044 closed with the skip-versus-rewrite finding still open.
