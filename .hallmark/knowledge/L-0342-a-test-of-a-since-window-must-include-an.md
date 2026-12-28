---
id: L-0342
kind: rule
scope: ["tests/stats*.rs", "src/commands/stats.rs"]
lens: evidence
source: ["H-0096/F1"]
status: accepted
used: 0
---
# A test of a --since window must include an item that ended before the window, or deleting the filter passes unnoticed.

If every fixture ends moments ago, the date filter never excludes anything, so removing it leaves the suite green. Tests should cover an item ended before the window, one inside it, the no-flag case, and a live item windowed by its updated_at. Pin any merged-count arm the same way, since an arm with no fixture is untested.
