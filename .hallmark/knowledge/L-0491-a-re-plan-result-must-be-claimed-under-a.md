---
id: L-0491
kind: rule
scope: ["src/replan.rs", "src/plans.rs"]
lens: correctness
source: ["H-0131/F8", "H-0131/F12"]
status: accepted
used: 0
---
# A re-plan result must be claimed under a lock, and a second result for stories already re-planned must be discarded, never recorded again.

The daemon and a manual hall plan again can plan the same held stories at once, and a slower run that finishes after a success must not add a second replanned event or a failure line. A second recording would replace a decision already applied as an item. Tell it by calling the record step twice for one plan and asserting the journal does not grow.
