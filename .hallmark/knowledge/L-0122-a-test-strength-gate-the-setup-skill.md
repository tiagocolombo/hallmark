---
id: L-0122
kind: rule
scope: ["plugin/skills/hallmark-setup/SKILL.md"]
lens: correctness
source: ["H-0045/F3", "H-0045/F6"]
status: accepted
used: 0
---
# A test-strength gate the setup skill suggests must work under how run_gate runs it: coverage thresholds need the coverage flag on the same run, and a diff-based mutation gate must compute its own diff against origin/<base>, not the local base.

Hallmark runs gates in an assay slot created with git worktree add --detach, and sets only HALL_ACTOR and HALL_NO_HOOKS, so no base branch or diff file is passed to the gate. A pytest --cov-fail-under threshold without --cov never enables pytest-cov and passes at any coverage. Hallmark fetches only refs/remotes/origin/<base>, while the local base can lag behind it, so a gate diffing against the local base can cover other PRs' code. Gates are also killed at the review timeout, so a suggested gate that runs long must be called out. Review setup-skill gate commands against assayer/mod.rs and run_gate before approving them.
