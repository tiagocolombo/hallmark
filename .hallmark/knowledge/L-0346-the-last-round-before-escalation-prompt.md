---
id: L-0346
kind: rule
scope: ["src/assayer/prompt.rs"]
lens: correctness
source: ["H-0100/F3"]
status: accepted
used: 0
---
# The last-round-before-escalation prompt section must key on rejects + 1 >= max_rejects alone, never also on rejects > 0.

With max_rejects = 1 the first review is the round that escalates, so a guard requiring a prior rejection silently skips the diagnosis request on exactly the round that needs it. Check that the section's condition in prompt::prepare matches the escalation test in record_verdict. A test at max_rejects = 1 should show the section on round 1.
