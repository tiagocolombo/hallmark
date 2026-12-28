---
id: L-0534
kind: rule
scope: ["src/autopilot.rs"]
lens: correctness
source: ["H-0141/F7", "H-0141/F2"]
status: accepted
used: 0
---
# The autopilot's pause between looks counts from the end of the look and is pinned by a boundary test.

The one-minute wait after a look that started nothing must be measured from when that look ends, because a slow failed look otherwise is retried at once. The test should advance the clock to the boundary and assert the look is skipped just before it and allowed just after, since a flipped comparison passes every other test.
