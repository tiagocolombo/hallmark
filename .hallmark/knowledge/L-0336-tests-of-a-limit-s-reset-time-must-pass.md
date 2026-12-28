---
id: L-0336
kind: rule
scope: ["src/runner.rs"]
lens: evidence
source: ["H-0095/F2"]
status: accepted
used: 0
---
# Tests of a limit's reset time must pass a fixed now, not the wall clock, or they fail in the minutes before the reset.

rate_limit reads the local clock itself, so a test bounded by Utc::now fails between 23:10 and 23:11 local time, and across a DST change. Use the fixed-clock variant and assert exact instants. A wall-clock bound passes at most times of day, which hides the flake from review.
