---
id: L-0489
kind: rule
scope: ["src/replan.rs"]
lens: correctness
source: ["H-0131/F4", "H-0131/F26"]
status: accepted
used: 0
---
# Leftover waiting and gave-up marker files must be cleared with no model run when no story is held, and an empty question list must not count as all answered.

A daemon that dies between recording a re-plan and removing its marker, or a removal whose error is ignored, leaves a file that would start a planning run over zero stories on every poll, or keep a false inbox entry that nothing offers to clear. Tell it by writing each marker with no held story and asserting that no run starts and the marker is removed by the next command or tick.
