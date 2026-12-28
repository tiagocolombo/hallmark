---
id: L-0512
kind: rule
scope: ["src/assayer/mod.rs"]
lens: correctness
source: ["H-0136/F6"]
status: accepted
used: 0
---
# A main checkout that planning reads live can change mid-run, so re-check its branch after the runs and say so.

When planning reads the person's main checkout without a lock, a branch switch during the run changes the files the planners see. Compare the checkout's state again after the runs finish and add a note to the reply if it changed. A test must cover a switch made between the runs.
