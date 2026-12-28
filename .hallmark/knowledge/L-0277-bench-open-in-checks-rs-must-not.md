---
id: L-0277
kind: rule
scope: ["src/assayer/checks.rs"]
lens: operability
source: ["H-0071/F11"]
status: accepted
used: 0
---
# Bench::open in checks.rs must not recreate per-gate logs or write headers before a check slot is claimed, or a waiting retry clobbers its log and logs a gate that never started.

When every check slot is busy, the assayer can retry the same round repeatedly, and each retry that opens the bench truncates the per-gate log and writes a 'gate starting' line before the first gate actually holds a slot. The result is near-empty logs and misleading live.log entries. Flag any change that moves the log truncation or start-line write ahead of slot acquisition, and check that a busy-slot retry leaves the previous log intact.
