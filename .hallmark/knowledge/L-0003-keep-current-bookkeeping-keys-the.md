---
id: L-0003
kind: rule
scope: ["src/refresh.rs", "src/ci.rs"]
lens: operability
source: ["H-0023/F5", "H-0023/F6", "H-0023/F7"]
status: accepted
used: 0
---
# Keep-current bookkeeping keys (the refresh `over` set and the CI give-up note) must include the PR head, and merged or closed PRs must leave the poll set.

A key built only from the item id stops a reopened PR, or a later base-merge push, from ever being refreshed or having its give-up reported again. Key `over` and the gave-up note by item plus pr_head, and filter out PRs seen MERGED or CLOSED so they are not polled forever. Check that any new state key also changes when the PR head changes.
