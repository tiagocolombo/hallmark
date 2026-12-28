---
id: L-0202
kind: rule
scope: ["src/assayer/verdict.rs", "src/commands/record.rs", "src/shipper.rs"]
lens: correctness
source: ["H-0067/F4", "H-0067/F7", "H-0067/F2"]
status: accepted
used: 0
---
# Only a verdict by `you` is labelled a human override; any other non-assayer actor is labelled as recorded by that actor with hall verdict, and the assayer's approval keeps its plain wording.

The override_by helper decides the wording in the report, the export (record.rs) and the PR comment (shipper.rs). Each of the three labels needs its own test: the assayer case, the you case, and another actor such as agent. A test that checks only the human-override text misses a regression that mislabels the assayer's own approval, so assert the assayer case too.
