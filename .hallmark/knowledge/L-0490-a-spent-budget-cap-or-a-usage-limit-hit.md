---
id: L-0490
kind: rule
scope: ["src/replan.rs", "src/intake.rs"]
lens: correctness
source: ["H-0131/F7"]
status: accepted
used: 0
---
# A spent budget cap or a usage limit hit during a retry loop must never count as a failed try.

A retry counter that increments on any non-success gives up after two cap or limit hits, so an answered story is never planned, even after the reset. Tests must run both a spent cap and a usage limit through the retry entry point, so that deleting either limited flag fails a test.
