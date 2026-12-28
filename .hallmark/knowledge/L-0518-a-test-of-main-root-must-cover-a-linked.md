---
id: L-0518
kind: rule
scope: ["src/git.rs"]
lens: correctness
source: ["H-0152/F2"]
status: accepted
used: 0
---
# A test of main_root must cover a linked worktree of a bare repository, not only an ordinary .git checkout.

main_root works out the main checkout by hand when the shared git directory is not named .git, with separate branches for bare repositories, submodules and separate git dirs. A test using only an ordinary repository passes even if the function returns the common dir instead of the toplevel. The test should add a linked worktree of a bare repo and assert the result equals both the bare directory and the first worktree path.
