---
id: L-0383
kind: map
scope: ["src/merger.rs", "src/shipper.rs", "src/config.rs"]
source: ["H-0103", "H-0114"]
status: accepted
used: 0
---
# Risk tiers: [merge] one_approval and two_approvals list path globs, approvals_needed sets the count, merger judge holds, merge() releases, and shipper risk_line writes the Risk section.

The [merge] config holds one_approval and two_approvals glob lists, and the reviewer can add needs_person on any change. Under [merge] needs_person = "note" the reviewer's request is written in the Risk line and the ready reason instead of holding, while lit paths and the path tiers still hold. The merger counts approvals from people on the current head, holds the pull request as lit with a reason that says what it needs, and releases the wait only inside merge(). shipper::risk_line writes the Risk section of the description and the same line on each review comment. Docs for the hold, the Risk section and the approval rule must change together.
