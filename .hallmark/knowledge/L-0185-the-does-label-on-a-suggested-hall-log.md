---
id: L-0185
kind: rule
scope: ["src/now.rs"]
lens: correctness
source: ["H-0074/F3"]
status: accepted
used: 0
---
# The does label on a suggested hall log action in the now view must say what the command returns in the current mode, not 'read its whole journal', when a headless run gets a narrowed default.

In a headless run (HALL_HEADLESS=1) bare `hall log <id>` returns only verdict, fix_submitted and checks, so a label that claims the whole journal makes the agent believe it has read every event. The same pair appears in inbox and watch output, so one label fix covers all of them. This was raised as a nit in round 2 of H-0074 and was still open when that item closed, so a later review should check the label rather than assume it was fixed.
