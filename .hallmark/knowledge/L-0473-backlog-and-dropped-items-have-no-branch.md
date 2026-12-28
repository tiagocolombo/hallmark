---
id: L-0473
kind: rule
scope: ["src/tui/app.rs", "src/tui/ui.rs", "src/board.rs", "src/git.rs", "src/web/**"]
lens: correctness
source: ["H-0128/F11", "H-0128/F22"]
status: accepted
used: 0
---
# Backlog and dropped items have no branch or worktree, so every reader of an item's branch, worktree or diff must guard on the empty value, not on the state.

Keying the guard on state misses a dropped backlog item that still has an empty branch, so git diff compares with whatever the main checkout is on. Readers such as the terminal app's worktree line, its open count and diff view should check for empty values. Tests should keep the main checkout on another branch with a commit so a missing guard shows up.
