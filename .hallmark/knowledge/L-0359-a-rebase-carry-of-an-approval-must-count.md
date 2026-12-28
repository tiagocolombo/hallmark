---
id: L-0359
kind: rule
scope: ["src/assayer/review.rs"]
lens: correctness
source: ["H-0099/F1"]
status: accepted
used: 0
---
# A rebase carry of an approval must count only open blockers and majors that are not pre-existing.

carry() decides whether an approved item's rebase keeps its approval. An open pre-existing blocker or major was already approved and must not force a full re-review, so the carry check has to skip findings whose pre_existing flag is set. Test it with a rebase that carries an approval while a pre-existing major is open, and check that an ordinary open major still forces a full review.
