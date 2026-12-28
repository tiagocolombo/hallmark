---
id: L-0140
kind: rule
scope: ["src/shipper.rs"]
lens: correctness
source: ["H-0053/F1"]
status: accepted
used: 0
---
# A follow-up item's PR description Why must be a pointer to the PR it follows up, never the generated request, because the request for a follow-up carries the PR's review comments.

When an item was created with --follow-up, pr_body must write 'Follow-up to <url>.' as Why, even when propose-ready got no --why. Falling back to Created.request would copy the review comment and CI log text into the description. A test should assert that the follow-up description has no review text in it.
