---
id: L-0412
kind: rule
scope: ["src/intake.rs"]
lens: correctness
source: ["H-0109/F8"]
status: accepted
used: 0
---
# A size check on a parent with parallel parts must count the open parts' lines and paths on the parent's card, since the parent's own branch is empty until the parts merge.

Until hall merge, a split parent's own branch has no changed lines, so a size check on it alone accepts a merge that later makes one review far too large. The card for a parent must add the open parts' lines and paths. A test should use a part large enough that the parent's own lines would pass the limit, and assert the merge is refused.
