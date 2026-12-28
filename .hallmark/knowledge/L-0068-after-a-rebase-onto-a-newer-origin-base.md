---
id: L-0068
kind: rule
scope: ["src/assayer/prompt.rs"]
lens: correctness
source: ["H-0028/F3"]
status: accepted
used: 0
---
# After a rebase onto a newer origin base, prepare() must diff from merge-base(origin/<base>, sha) so other merged PRs stay out of the review.

If the local base branch is behind origin, resolving the base to the local branch makes the review diff include every commit the user has not pulled. The review should start from the fork point with the freshly fetched origin base whenever the local fork point is an ancestor of the commit. A test should show a rebased branch is reviewed only against its own changes.
