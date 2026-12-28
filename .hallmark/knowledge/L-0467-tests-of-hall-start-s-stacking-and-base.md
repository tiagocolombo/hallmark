---
id: L-0467
kind: rule
scope: ["src/backlog.rs", "tests/backlog.rs"]
lens: evidence
source: ["H-0128/F4", "H-0128/F15"]
status: accepted
used: 0
---
# Tests of hall start's stacking and base choice must run the real git checks on real branches, with origin/<base> ahead of the local base and the main checkout on another branch.

A unit test that passes fake closures into the choice function never runs the lookup that decides stacking, so breaking that lookup passes. The start-point tests also need a remote whose base is newer than the local one and a main checkout on a different branch, or a start from the local base or HEAD passes unnoticed. Confirm by swapping the lookup's arguments or replacing it with an always-true check and seeing a test fail.
