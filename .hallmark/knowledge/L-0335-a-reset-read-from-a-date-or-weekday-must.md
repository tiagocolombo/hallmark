---
id: L-0335
kind: rule
scope: ["src/runner.rs"]
lens: correctness
source: ["H-0095/F1", "H-0095/F7"]
status: accepted
used: 0
---
# A reset read from a date or weekday must be the next such moment after now, and one that names today or lies far off must fall back to the short wait.

rate_limit's resets_at turns 'resets Oct 30' or 'resets Fri 9am' into a clock instant. A date that names today and has already begun, or a reset many days away, produced a pause of a year or a wait that repeated every 30 minutes. To check a change, read a date-only reset on the day it names and a weekday reset a week out, and confirm the pause stays inside the fallback window.
