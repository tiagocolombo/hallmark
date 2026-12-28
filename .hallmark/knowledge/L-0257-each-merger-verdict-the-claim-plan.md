---
id: L-0257
kind: rule
scope: ["tests/merger.rs", "src/merger.rs"]
lens: evidence
source: ["H-0083/F3", "H-0083/F7", "H-0085/F4"]
status: accepted
used: 0
---
# Each merger verdict the claim plan produces, and each base-tip guard (the red block, the running-tip wait, the read-failure hold, the every-pass re-read), needs a test that fails when its guard is removed, including a Rebase verdict reached while another PR on the base is merging.

Mutation checks on the claim rules (CI-pending claims, held or red PRs not claiming, busy-base handling) passed the whole test suite when they were not each pinned. The busy-base check must be exercised for Rebase verdicts as well as Merge verdicts, or freezing all lanes while a merge waits for delivery passes unnoticed. The stop-the-line guards need the same treatment: a test where the only ready PR would merge if the guard were removed, so the guard's deletion changes the outcome. Write one test per guard and verify it by reverting the guard.
