---
id: L-0168
kind: rule
scope: ["src/commands/flow.rs", "src/delivery.rs"]
lens: correctness
source: ["H-0064/F1"]
status: accepted
used: 0
---
# While a Delivery-office rebase request is pending and the base is not an ancestor of HEAD, hall ready and hall propose-ready must refuse with WRONG_STATE and keep the request rather than send the conflicting commit to review.

The rebase_requested flag is erased by the transition into checks or awaiting_you, so a ready call that passes through silently drops the request and wastes a review (H-0054). The refusal's next actions must name the two real paths: let the Delivery office rebase a held item (hall retry <id>), or rebase it yourself and run hall ready again. A branch already on its base must still go to review unchanged. Check that every entry point that reaches the ready transition, including the terminal app's ready, goes through the same guard.
