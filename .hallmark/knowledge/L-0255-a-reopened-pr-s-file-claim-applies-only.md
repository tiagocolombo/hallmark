---
id: L-0255
kind: rule
scope: ["src/merger.rs"]
lens: correctness
source: ["H-0083/F2", "H-0083/F10"]
status: accepted
used: 0
---
# A reopened PR's file claim applies only to newer PRs in the merger, and ADR 0050, DESIGN.md and how-it-works.md must state that same rule.

The merger lets an older ready PR merge ahead of a newer reopened PR on the same file, which avoids a second rebase of the reopened PR. The docs in ADR 0050, DESIGN.md and how-it-works.md were left saying a reopened item blocks every PR on its files, so they disagreed with the code. Any change to claim rules must update the ADR and both docs in the same commit, and must keep the test that pins an older PR going first.
