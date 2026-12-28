---
id: L-0520
kind: map
scope: ["tests/suite.rs", "tests/common/mod.rs", "tests/tui.rs"]
source: ["H-0152"]
status: accepted
used: 0
---
# The integration tests are one program, tests/suite.rs, and every other file in tests/ must be listed there.

Integration test files are modules of tests/suite.rs, which share one compile and run in parallel, and a check fails when a tests/ file is not listed. tests/tui.rs stays its own program because it holds the daemon lock. Test repositories are copied from one template built once per program in tests/common, so a new test should use that copy rather than build a repo with git.
