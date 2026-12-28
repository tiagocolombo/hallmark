---
id: L-0366
kind: rule
scope: ["src/assayer/security.rs"]
lens: correctness
source: ["H-0104/F9", "H-0104/F14"]
status: accepted
used: 0
---
# A pass finding at the same file and line as a reviewer finding is dropped only when the reviewer's finding is at least as severe.

Matching on file and line alone let a reviewer nit hide a pass blocker at the same place, so the blocker vanished from the verdict. Tests must include a nit-plus-blocker case and a reviewer-blocker-plus-pass-minor case, because equal-severity cases still pass if the comparison is changed from less-or-equal to equal.
