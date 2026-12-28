---
id: L-0411
kind: rule
scope: ["src/intake.rs", "src/config.rs"]
lens: correctness
source: ["H-0109/F7", "H-0109/F12"]
status: accepted
used: 0
---
# A [budget.intake] model must win over intake_model and intake_fast_model on every planning path, including the fast path used when no other item is open.

The fast path picks intake_fast_model when the board is empty, and it must still honour a configured table model, as the documented precedence says. Check this with a test that sets a table model, runs with an empty board and asserts the model passed to both runs. The no-merge path shares the same choice and must not say no open items while items are open.
