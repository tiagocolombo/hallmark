---
id: L-0285
kind: rule
scope: ["docs/DESIGN.md", "docs/how-it-works.md", "docs/commands.md", "src/index.rs"]
lens: repo_rules
source: ["H-0085/F5", "H-0095/F3"]
status: accepted
used: 0
---
# When a new inbox entry kind is added, every inbox inventory must list it: the DESIGN.md inbox table, the how-it-works 'When Hallmark needs you' list, the hall inbox row in commands.md, and the InboxEntry kind doc comment.

The inbox has several prose inventories of its entry kinds, and each goes stale silently when a kind is added in code. If the new kind counts as an escalation, ADR 0031's list of what reaches a person changes too, so it needs an amending record rather than a rewrite. A reviewer should check all of these and the README when a kind is added, since a missing row is a finding even when the code and tests are correct.
