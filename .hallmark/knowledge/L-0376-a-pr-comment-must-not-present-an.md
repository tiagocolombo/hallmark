---
id: L-0376
kind: rule
scope: ["src/shipper.rs"]
lens: operability
source: ["H-0102/F2"]
status: accepted
used: 0
---
# A PR comment must not present an approval's summary as covering problems that a later step dropped.

When a verifier removes blockers, the approving round's summary still names them, so the PR comment reads as if the reviewer's concerns stand. The comment should list the findings that were dropped with their reasons and say the approval followed that check. Check this whenever a step can remove findings after the reviewer has written its summary.
