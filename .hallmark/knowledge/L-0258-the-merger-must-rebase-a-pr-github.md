---
id: L-0258
kind: rule
scope: ["src/merger.rs", "src/ci.rs"]
lens: correctness
source: ["H-0083/F6"]
status: accepted
used: 0
---
# The merger must rebase a PR GitHub reports CONFLICTING without waiting for pull_request CI to report, because GitHub runs no pull_request checks on a conflicting PR.

A PR that opens already conflicting never gets CI results on its head, so a rule that waits for green checks before rebasing leaves it unrebased and its files claimed forever. This applies when the repo's CI runs only on pull_request. Test the conflicting-without-checks case directly rather than assuming CI reports first.
