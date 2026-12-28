---
id: L-0339
kind: map
scope: ["src/commands/stats.rs"]
source: ["H-0096"]
status: accepted
used: 0
---
# hall stats folds each ended item's journal through findings::Ledger and counts verdicts, fixes and failed checks for the reader's reply.

--since filters items by ended_at once they have ended and by updated_at while they are still live, through a pure in_window function. Items whose journal cannot be read are listed in items.unreadable rather than dropped. The web Records tiles and the CLI text both read this one reply, so changes to it reach both surfaces.
