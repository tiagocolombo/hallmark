---
id: L-0280
kind: rule
scope: ["src/merger.rs"]
lens: correctness
source: ["H-0085/F1", "H-0085/F7", "H-0085/F8", "H-0106"]
status: accepted
used: 0
---
# With merge require_ci off, a base tip with zero check runs is green at once; the bounded new-tip wait applies only when require_ci is on.

The merger holds merges while a base tip's checks are queued or running, and while a new tip has no check runs yet, but that no-check-runs wait is bounded. A repo with no CI never gets check runs, so with require_ci = false the wait must not apply and the queue must not pause after each base change. Tests in tests/merger.rs must show a zero-check tip proceeds with require_ci off and still waits with it on, and that red and running tips still hold.
