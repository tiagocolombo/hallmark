---
id: L-0142
kind: rule
scope: ["src/shipper.rs"]
lens: correctness
source: ["H-0053/F3"]
status: accepted
used: 0
---
# The PR description footer must say the review is in the comments only when a review comment is actually posted, so it must follow the review_comment setting and the gh outcome.

pr_body must branch on whether the review comment will be posted. With review_comment set to empty, or when gh is missing or prints no PR URL, the footer should say the review stays local. Tests that ship with review_comment empty should check the footer text, not only the PR URL.
