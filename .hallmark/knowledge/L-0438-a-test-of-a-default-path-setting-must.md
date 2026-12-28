---
id: L-0438
kind: rule
scope: ["src/config.rs", "tests/project.rs"]
lens: evidence
source: ["H-0120/F2"]
status: accepted
used: 0
---
# A test of a default path setting must assert the resolved default with the home folder set, not only explicit paths.

Tests that always pass an absolute path or a fresh folder cannot notice a change to the default or to ~ expansion. Set the home folder in the test environment and assert the value a default-only run produces, along with a relative and a ~ value.
