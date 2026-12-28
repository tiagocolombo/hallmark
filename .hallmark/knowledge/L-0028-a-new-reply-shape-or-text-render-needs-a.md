---
id: L-0028
kind: rule
scope: ["src/commands/watch.rs", "src/commands/status.rs", "src/commands/meta.rs", "src/commands/threads.rs", "src/planner_eval/**", "tests/snapshots/**", "tests/foundation.rs", "tests/threads.rs"]
lens: evidence
source: ["H-0008/F5", "H-0111/F2", "H-0124/F4"]
status: accepted
used: 0
---
# A new reply shape or text render needs a pinned expected output, and exact assert_eq literals of the JSON and text are an accepted pin in place of an insta snapshot.

A text render a person reads on a terminal, such as the planner eval's per-case results, totals and not-answered line, has no test that fails if one line is deleted or reordered unless its whole output is pinned. Pin the full render for a right case, a wrong case, a skipped case and a dry run, with exact literals. Reading the tests for the JSON reply alone does not cover the text.
