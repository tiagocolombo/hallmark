---
id: L-0170
kind: rule
scope: ["tests/**", "src/commands/flow.rs"]
lens: evidence
source: ["H-0064/F1"]
status: accepted
used: 0
---
# A test of the refusal's next actions for a held item must assert that next names hall retry <id> and not hall status, because an agent told to wait for the office on a held item waits forever.

lease::candidates skips held items until they are retried, so the held-item hint is the one place the wording differs by state. Mutating the hint to always print hall status or always print hall retry must fail some test; a test that only checks next contains the rebase command passes under both mutations. Run the held and unheld cases as separate tests.
