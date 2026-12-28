---
id: L-0514
kind: rule
scope: ["src/commands/stats.rs", "src/commands/record.rs", "src/commands/status.rs"]
lens: correctness
source: ["H-0138/F1"]
status: accepted
used: 0
---
# Time arithmetic on a user-given window must be checked, because jiff Timestamp +/- panics outside years -9999 to 9999.

A window such as --since or --wait is parsed from user input and then subtracted from now, and jiff's Timestamp operators panic past its range where chrono did not. Use the checked forms and report a clear error or treat an out-of-range bound as unbounded. To tell whether a change holds, run the command with an extreme value like 9999999d and confirm it answers rather than panics.
