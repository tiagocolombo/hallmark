---
id: L-0149
kind: rule
scope: ["src/trace.rs", "src/commands/trace.rs"]
lens: correctness
source: ["H-0054/F7"]
status: accepted
used: 0
---
# When deciding whether a run is still going, sample its lock before reading its stream, because reading first lets a run that ends between the two reads look interrupted.

If the stream is read and then the lock is checked, a run that writes hall_run_end and drops its lock in between is seen with no end line yet and an unlocked file, so it reads as interrupted and --follow stops with the wrong state. Checking the lock first means a lock still held is a live run, and a free lock means the end line is already on disk. Tell by a follow loop that stops with stopped interrupted on a run that finishes normally.
