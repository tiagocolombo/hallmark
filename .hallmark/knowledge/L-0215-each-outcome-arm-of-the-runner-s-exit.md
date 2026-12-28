---
id: L-0215
kind: rule
scope: ["src/runner.rs"]
lens: evidence
source: ["H-0077/F1"]
status: accepted
used: 0
---
# Each outcome arm of the runner's exit/timeout/error decision needs its own test that fails when that arm is reverted, not only a test of the helper that returns the error.

A test named for 'a wait error is not a timeout' that only checks the io::Error is passed up proves nothing about the match in exec, because reverting the arm leaves it green. Pin the decision in the pure settle-style function with one case per outcome (exit, timeout, error), and check that the timeout case fails if the Err arm goes back to Timeout. Apply this to any reviewed change that adds or edits such an arm.
