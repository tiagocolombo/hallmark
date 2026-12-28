---
id: L-0250
kind: rule
scope: ["src/event.rs", "src/words.rs"]
lens: operability
source: ["H-0062/F19"]
status: accepted
used: 0
---
# A reasons_delivered record written for a run that received no words must not be shown as the words having gone to that run.

words::delivered records a marker after every reviewer, fixer and Delivery run, even when nothing was pending, with an until time that can predate a reason given during the run. Journal readers (hall log, hall status, the terminal app) then print that the words went to the run, which misleads the person about a reason still pending. Show or write the marker only when words were actually handed over, and check the until time against reasons given while the run was going.
