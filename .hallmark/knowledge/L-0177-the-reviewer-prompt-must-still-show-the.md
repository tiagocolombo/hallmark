---
id: L-0177
kind: rule
scope: ["src/assayer/prompt.rs", "src/words.rs"]
lens: correctness
source: ["H-0062/F9"]
status: accepted
used: 0
---
# The reviewer prompt must still show the note on the latest Ready event whatever actor wrote it, because the Delivery office and the shipper send rounds to review with their own notes.

Before the words change, the reviewer saw the note on the latest Ready event. Filtering to person-authored notes lost the Delivery office's and shipper's notes, and the newest agent note anywhere in the journal could be a stale one from an earlier round. The check: a Delivery-office or shipper ready note appears in the reviewer prompt for its own round, and an old agent note does not. This finding was still open at the last round.
