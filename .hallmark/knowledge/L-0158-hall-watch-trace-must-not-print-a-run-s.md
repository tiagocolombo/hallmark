---
id: L-0158
kind: rule
scope: ["src/commands/watch.rs", "src/now.rs"]
lens: correctness
source: ["H-0054/F11"]
status: accepted
used: 0
---
# hall watch --trace must not print a run's latest steps both as now.log lines and as tracer lines, since the two sources overlap.

now::following adds the run's last one or two rendered steps to the now log, and the tracer then prints the same new steps again, so text output shows each step twice and JSON output repeats them. When the watch view adds a trace, check that only one of the two paths emits run steps. A snapshot or JSON test that counts step lines per run would catch it.
