---
id: L-0148
kind: rule
scope: ["src/trace.rs"]
lens: correctness
source: ["H-0054/F4"]
status: accepted
used: 0
---
# A run's liveness in the trace module must come from its own lock file, never from the item lease, so runs made without a lease (resume, library distill) are not read as interrupted.

Runs that claim no item lease, such as the daemon's resume worker running claude -p --resume on a development item, have no lease for mark_interrupted to find. Treating a stream with no end line as interrupted when no live lease exists then reports a running resume as dead, and --follow stops early. A stream with no end line should count as interrupted only when its per-run lock can be taken.
