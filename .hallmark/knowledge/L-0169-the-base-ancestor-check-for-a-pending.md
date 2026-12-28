---
id: L-0169
kind: rule
scope: ["src/commands/flow.rs", "src/git.rs"]
lens: correctness
source: ["H-0064/F3"]
status: accepted
used: 0
---
# The base-ancestor check for a pending rebase must first test git::rebase_in_progress, because a half-finished rebase has HEAD on origin/main and so passes an ancestor-only check.

During a conflicted `git rebase origin/main`, HEAD is detached on the base, so an ancestor check says the branch is already rebased and the transition erases the request while the conflicts are still unresolved. Refuse with next actions to run rebase --continue or rebase --abort first. A test for this should leave a conflicting rebase in progress and run propose-ready, not only test a clean branch.
