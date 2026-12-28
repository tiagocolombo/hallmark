---
id: L-0367
kind: rule
scope: ["src/assayer/review.rs"]
lens: correctness
source: ["H-0104/F11", "H-0104/F13"]
status: accepted
used: 0
---
# A person's words are marked delivered only at the point the round's verdict will be recorded, after every point where the round can be discarded.

Marking words delivered before a later step lets a round that is stopped or pulled back use up a ready note that the next run never sees. Place the delivery mark after the last discard check, and have a test on the discard path assert that no delivered-words record was written.
