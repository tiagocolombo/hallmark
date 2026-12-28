---
id: L-0262
kind: rule
scope: ["src/assayer/rebased.rs", "src/git.rs"]
lens: security_tenancy
source: ["H-0082/F8", "H-0082/F11", "H-0082/F14"]
status: accepted
used: 0
---
# The rebased.rs git diff must pin its output options, including submodule display, so user or .gitmodules config cannot hide or reshape what the comparison sees.

Git runs with the user's config, and settings like diff.noprefix, diff.context = 0, a textconv driver, diff.ignoreSubmodules, diff.submodule or a .gitmodules ignore = all change the header parsing, the context lines, the content, or whether a gitlink change appears at all. The effects are a sensitive path missed, a moved hunk carried with no review, or a submodule bump carried unseen. Also check that GIT_DIFF_OPTS in the environment cannot override the pins, since git::command clears only GIT_DIR, GIT_WORK_TREE and GIT_INDEX_FILE. Pin --ignore-submodules=none and --submodule=short along with the existing options, and test each setting that is pinned.
