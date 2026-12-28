---
id: L-0348
kind: rule
scope: ["src/event.rs"]
lens: evidence
source: ["H-0100/F2"]
status: accepted
used: 0
---
# A later non-escalating verdict must clear the escalation diagnosis, and a test must show it after an approving round.

Item.escalation is set by the escalating verdict and must be cleared by any later verdict that does not escalate, so status and inbox stop showing an old diagnosis on a hallmarked item. Test this by escalating, running retry and resubmit, then approving, and asserting status and inbox no longer carry the old summary. A test that stops at the escalation passes with the clearing removed.
