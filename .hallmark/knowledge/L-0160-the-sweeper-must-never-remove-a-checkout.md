---
id: L-0160
kind: rule
scope: ["src/sweeper.rs", "src/event.rs"]
lens: correctness
source: ["H-0061/F1"]
status: accepted
used: 0
---
# The sweeper must never remove a checkout the user made, such as one registered by hall adopt in the current checkout; it may remove only worktrees Hallmark created.

A user's own worktree can hold gitignored files such as .env and node_modules, and hall adopt in that checkout records own_worktree false. Removal is gated on the journal's own_worktree flag, and older journals that have adopted true but no flag must fold to not-owned so the sweeper leaves them alone. Check that any change to ownership folding keeps this default, and that a test covers an adopted checkout on a finished item's branch.
