---
id: L-0337
kind: rule
scope: ["src/index.rs", "src/commands/status.rs"]
lens: operability
source: ["H-0095/F4", "H-0095/F13", "H-0095/F14"]
status: accepted
used: 0
---
# A paused entry's retry action must match what ended the pause: resume for Claude's limits, hall budget --grant for a spent cap.

Resuming a spent daily cap lifts the pause, and the next model run pauses again at once, so offering resume there sends the person into a loop of notifications. The grant offered for a cap should come from the repo that spent it (Pause.repo), not from reading the reason text, or another served repo's inbox offers it. Docs that name the retry for a budget pause (commands reference, design docs, the decision record) must name the same action in the same change.
