---
id: L-0377
kind: rule
scope: ["src/assayer/review.rs"]
lens: correctness
source: ["H-0103/F2"]
status: accepted
used: 0
---
# A carried rebase approval must copy the reviewer's needs_person, or the later merger wait silently drops.

When a rebase is carried forward on an approval, the new verdict is built from the item's stored fields, and any field the next step reads, such as needs_person, must be copied across. Otherwise a person's requirement disappears after a base rebase and the merger lets the pull request go without the required approval. Check the carry path in review.rs for each verdict field the merger or the prompt uses, and pin the copy with a test that fails if it is dropped.
