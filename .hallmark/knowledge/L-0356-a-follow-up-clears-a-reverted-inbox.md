---
id: L-0356
kind: rule
scope: ["src/index.rs", "src/reverts.rs"]
lens: correctness
source: ["H-0101/F2", "H-0101/F6"]
status: accepted
used: 0
---
# A follow-up clears a reverted inbox entry only when it was created after the revert, not when an earlier follow-up names the same PR.

Skipping the entry on any follow-up hid a revert from people who had already made a follow-up before it happened. Compare the follow-up's created_at with the reverted event's time. Test a follow-up made before the revert, which must leave the entry visible, and one made after it, which must clear it.
