---
id: L-0470
kind: rule
scope: ["src/commands/start.rs", "src/commands/new.rs"]
lens: operability
source: ["H-0128/F8"]
status: accepted
used: 0
---
# A start that fails after creating its branch must remove the branch and worktree it made, so the same item can be started again.

If a post-checkout hook or a killed command leaves the branch behind, the next start fails and the hints offer a second item that loses the original request and criteria. The failed start should undo its own branch and worktree, and any leftover branch should get a hint that clears it and restarts the same item. Test by making the checkout fail and then starting the item again.
