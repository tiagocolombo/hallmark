---
id: L-0281
kind: rule
scope: ["src/merger.rs", "src/commands/queue.rs"]
lens: operability
source: ["H-0085/F3", "H-0085/F9"]
status: accepted
used: 0
---
# A base recorded red at a given tip must stay stopped when its check-runs read fails, and hall queue must use the same recorded red set as the worker.

When the check-runs API errors, an unreadable tip must not be read as green, since that silently turns off the stop-the-line guard. The worker and hall queue each build their own look, so queue must load the recorded red bases and pending tips the same way the worker does, or queue shows a held PR as ready during an outage. A test should make the read fail and assert the PR stays queued with no guard-off wording.
