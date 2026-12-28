---
id: L-0144
kind: rule
scope: ["src/commands/new.rs"]
lens: first_principles
source: ["H-0053/F5"]
status: accepted
used: 0
---
# A follow-up request must skip Hallmark's own review comments (delivery::is_ours) before it copies PR comments to the dev agent as feedback.

Every shipped PR now carries Hallmark's review comment, so follow_up_request would otherwise tell the agent to address findings that are already fixed. Filter with is_ours, which recognises REVIEW_MARK and the older record line, and keep the human comments. Add a test with a Hallmark comment on the PR.
