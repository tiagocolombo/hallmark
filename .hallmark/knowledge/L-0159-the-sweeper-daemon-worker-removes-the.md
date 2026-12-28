---
id: L-0159
kind: map
scope: ["src/sweeper.rs", "tests/sweeper.rs", "docs/decisions/0040-sweep-finished-worktrees.md"]
source: ["H-0061"]
status: accepted
used: 0
---
# The sweeper daemon worker removes the worktree of each finished item once its PR has merged or closed, or straight away when it shipped with no PR.

The sweeper is a daemon worker (ADR 0040, numbered 0040-sweep-finished-worktrees) that runs git worktree remove on a closed top-level item's worktree and then records worktree_removed. Whether Hallmark made the worktree comes from the journal's own_worktree flag on created, so the sweeper only touches checkouts it created. Kept worktrees are remembered in sweeper.json with the time of the last attempt, and the swept state is folded from worktree_removed. Read these pieces together before changing any of them.
