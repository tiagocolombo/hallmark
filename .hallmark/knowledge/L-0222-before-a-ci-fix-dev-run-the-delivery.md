---
id: L-0222
kind: map
scope: ["src/delivery.rs", "src/ci.rs", "src/state.rs"]
lens: correctness
source: ["H-0078"]
status: accepted
used: 0
---
# Before a CI fix dev run, the Delivery office re-reads the PR's checks: green records pr_checks passed and moves the item from development to closed through a restored event, running holds it, and red passes the currently failing lines to the fix run.

This closes the gap where a shipped PR's CI failure was never read again after a re-run went green, so ci_fix_requested never cleared. The restored transition is a development to closed move that writes no shipped event, so the CI watch and merge watch pick the item up again. The restore is guarded by the PR head still equal to the hallmarked sha and by a clean worktree; a teammate's push to the PR holds the item instead.
