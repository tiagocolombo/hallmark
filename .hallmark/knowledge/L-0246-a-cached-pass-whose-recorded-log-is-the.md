---
id: L-0246
kind: rule
scope: ["src/assayer/checks.rs", "src/assayer/cache.rs"]
lens: correctness
source: ["H-0071/F4"]
status: accepted
used: 0
---
# A cached pass whose recorded log is the file the current round is about to truncate must not be served as a hit.

When a round is re-run after the daemon stopped mid-round, the bench empties that round's log file before the gates run, so a cached hit that points at the same log path would point at an empty file. The hit check must drop any cached pass whose log equals the current round's checks log path, and the gate then reruns. Because forced-prefix logic goes through the same hit check, the gates before it are rerun too. Look for this when a cache hit's log path can equal the log path the current run opens.
