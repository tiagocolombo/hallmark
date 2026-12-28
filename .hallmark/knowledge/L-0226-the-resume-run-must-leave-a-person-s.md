---
id: L-0226
kind: rule
scope: ["src/resume.rs"]
lens: correctness
source: ["H-0062/F10"]
status: accepted
used: 0
---
# The resume run must leave a person's words to a pending Delivery office run, using the same pending-office checks as the session hooks.

resume::words checks only that the item is in Development or AwaitingYou, so a resume run can take the person's retry or pull-back reason while the office still has a rebase, feedback or CI-fix request for that item. The office's own run then never sees the words, and reasons_delivered records a delivery that did not reach the agent that acts on the request. Before a resume run takes words, check item.rebase, item.feedback and item.ci_fix the way the session hook does, and add a test where one of them is set.
