---
id: L-0418
kind: rule
scope: ["src/instances.rs", "src/commands/trace.rs", "src/commands/ps.rs", "tests/ps.rs"]
lens: evidence
source: ["H-0113/F2"]
status: accepted
used: 0
---
# Each long-running kind that hall ps lists needs a test that fails when its registration line is deleted, including trace --follow.

A test should start the process, find its entry through hall ps with the kind filter, and check the kind name, then stop it and check the entry and its files are gone. Without this, a kind can stop registering without any test failing, as trace --follow did in H-0113. Terminal-app registration needs a terminal, so it can only be checked by reading the code.
