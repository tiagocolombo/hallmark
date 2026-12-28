---
id: L-0242
kind: rule
scope: ["tests/assayer.rs", "src/commands/review.rs"]
lens: evidence
source: ["H-0067/F5", "H-0067/F2"]
status: accepted
used: 0
---
# Each actor branch of the hall verdict gate, including you inside a headless run, and each actor-dependent wording in the export and report, needs its own test that fails when that branch is changed.

The verdict gate refuses agent, fixer and any other actor, and refuses you when HALL_HEADLESS is set, and the record words a you approval as a human override. The review found that tests covered only some of these, so reverting the you-in-headless refusal or the export's override line passed everything. Before accepting a test of this gate, check that each branch is hit by a case that would fail without it.
