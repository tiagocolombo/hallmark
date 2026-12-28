---
id: L-0082
kind: rule
scope: ["src/index.rs"]
lens: data_migrations
source: ["H-0034/F1"]
status: accepted
used: 0
---
# A build that takes over a SQLite index written by an older hall must re-fold the rows that older build wrote, and its ownership check must sit inside the same write transaction.

An older build can write item rows without fields the newer Item model has, such as rebase, after a newer owner's mark has gone stale. Checking owned_by_newer outside the write lets a race or a stale mark bring back the dropped data. The check and the write belong in one BEGIN IMMEDIATE transaction, and the newer build must clear and re-fold when the recorded fields lack any of its own, when there is no mark, or when items_stale is set. To tell whether it holds, run an older build after the owner has been quiet for over an hour and confirm the next newer sync restores the dropped fields.
