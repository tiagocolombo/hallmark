---
id: L-0340
kind: rule
scope: ["src/commands/stats.rs"]
lens: correctness
source: ["H-0096/F4"]
status: accepted
used: 0
---
# A dispute counts as rejected only after a later verdict rules on it; one left unruled when the item drops or escalates stays pending.

A fixer's dispute is recorded on a finding, but no review may ever see it, for example when the item is dropped or escalates on failed checks first. Counting such a dispute as turned down misstates how the reviewer handled it. Check that a verdict's prior clears the dispute from the unruled set before it is counted as upheld or rejected.
