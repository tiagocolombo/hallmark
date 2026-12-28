---
id: L-0533
kind: rule
scope: ["src/autopilot.rs", "src/commands/start.rs", "tests/backlog.rs"]
lens: evidence
source: ["H-0141/F9"]
status: accepted
used: 0
---
# A retry or try limit in a backlog look needs a test with more failing items than the limit.

The autopilot look tries at most a fixed number of backlog items before it stops. A test with only two failing items cannot detect removal or enlargement of that limit, so the test must have more items than the limit and assert how many were attempted. Without it, a broken setup step can run once per backlog item under the repository lock.
