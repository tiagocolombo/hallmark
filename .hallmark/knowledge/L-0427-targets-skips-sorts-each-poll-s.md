---
id: L-0427
kind: map
scope: ["src/daemon/targets.rs", "src/daemon/run.rs"]
source: ["H-0119"]
status: accepted
used: 0
---
# targets::Skips sorts each poll's registered repos into served and skipped, so only served repos get worker jobs and skip changes are logged once.

The registry refresh opens each registered repo once per poll, the same open used for [parallel], and Skips classifies it as served, skipped with a reason (missing directory or not initialized), or changed. run.rs starts jobs only for served repos and calls record_skip_change for each change, which writes one log line and one state entry; the entry is removed when the repo comes back.
