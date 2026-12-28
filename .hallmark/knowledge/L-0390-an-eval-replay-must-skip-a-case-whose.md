---
id: L-0390
kind: rule
scope: ["src/commands/eval.rs"]
lens: correctness
source: ["H-0105/F6"]
status: accepted
used: 0
---
# An eval replay must skip a case whose reviewed commit is its own fork point, with the reason shown, rather than review an empty range.

When a merge-commit merge leaves the first-reviewed commit inside the base, the fork point of that commit equals the commit itself, so the replayed diff is empty and the case scores as a miss for reasons unrelated to the reviewer. The replay should detect fork_point(base, sha) == sha and record a skipped case with a reason. A test should merge the branch with a merge commit and assert the case is skipped rather than scored.
