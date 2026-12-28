---
id: L-0488
kind: map
scope: ["src/replan.rs", "src/worker.rs"]
source: ["H-0131"]
status: accepted
used: 0
---
# src/replan.rs re-plans the held stories of a plan once their questions are answered, driven by the planner daemon worker and by hall plan again.

The planner worker ticks, finds plans with a waiting marker and no open question, and runs the PM and the Lead over only the held stories. The result is recorded once per plan under a lock file, and a second result for the same stories is discarded. Failures count toward two tries before a replan_failed inbox entry appears, while a spent budget or usage limit is not a failed try; marker files named waiting and gave-up sit beside the plan.
