---
id: L-0076
kind: rule
scope: ["src/shipper.rs"]
lens: correctness
source: ["H-0032"]
status: accepted
used: 0
---
# When an adopted or reopened item's PR has already merged, the shipper must record shipped with nothing pushed only if the hallmarked work is already in the latest base, and hold otherwise.

The merged-PR branch in the shipper decides between closing the item and holding it as ship_failed. The check that proved the work was already upstream was a merge-tree test against the latest base, not a plain commit comparison. Hold only when the merge would lose hallmarked work, so a PR that merged with the rebase in it (as H-0011 did with #7) closes cleanly. A review should confirm the hold path still triggers when the hallmarked commits are absent from the base.
