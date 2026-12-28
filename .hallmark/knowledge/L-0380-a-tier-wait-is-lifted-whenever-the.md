---
id: L-0380
kind: rule
scope: ["src/merger.rs"]
lens: correctness
source: ["H-0103/F8"]
status: accepted
used: 0
---
# A tier wait is lifted whenever the merger decides to merge, even when the required count has dropped to zero.

If a path is removed from a risk tier while a pull request waits for it, the required count becomes zero and the release code that only runs when the count is above zero never fires. The branch then stays stuck behind that hold on every pass. Release the wait whenever the judge says merge, whatever the count, and test the case where the requirement is removed.
