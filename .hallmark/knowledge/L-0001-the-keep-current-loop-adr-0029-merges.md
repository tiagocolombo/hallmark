---
id: L-0001
kind: map
scope: ["src/refresh.rs", "src/ci.rs", "docs/decisions/0029-keep-shipped-prs-current.md"]
lens: first_principles
source: ["H-0023"]
status: accepted
used: 0
---
# The keep-current loop (ADR 0029) merges the base into shipped PR branches from refresh.rs, and CI watching is separate in ci.rs.

refresh::tick picks due shipped items that have a PR URL, a pr_head and a worktree, then merges the latest base into the PR branch. A clean merge is pushed with a base-merge hallmark and no re-review; a conflict reopens the item into fixing with a failed merge check, and the shipper updates the PR afterward. CI state never gates this, but ci.rs watches the resulting push on its own clock, so the two modules must agree on what the last push time and PR head are.
