---
id: L-0236
kind: rule
scope: ["src/merger.rs", "src/event.rs"]
lens: operability
source: ["H-0080/F9", "H-0080/F12"]
status: accepted
used: 0
---
# A merge command that exits 0 is not a merge: if GitHub still reports the PR OPEN about ten minutes after pr_merged, the merger must hold the item merge_failed, and hall retry must clear merged so the merge is tried again.

gh pr merge exits 0 when it queues the PR with a merge queue or --auto, or when the merge group later fails. Without a stuck check the base stays blocked with no inbox entry. Test it by backdating pr_merged by thirty minutes with the fake state at OPEN, then assert the merge_failed hold, the inbox entry, and a fresh merge after retry.
