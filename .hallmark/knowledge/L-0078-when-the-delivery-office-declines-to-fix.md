---
id: L-0078
kind: rule
scope: ["src/delivery.rs", "src/index.rs"]
lens: correctness
source: ["H-0030/F2", "H-0030/F8"]
status: accepted
used: 0
---
# When the Delivery office declines to fix a red PR (head moved, worktree missing or dirty, new comment it cannot act on), it must append a ci_fix_declined event at every such give-up point, and the index must surface it as an escalation, never as a notice that says the office is fixing it.

A silent Idle return on a moved PR head leaves the index showing a notice that promises a fix nobody will make, and the human never sees it. The conflict and comment branches of the office give up in several places, and each must go through the same decline step, because a comment that stays new re-runs that branch every tick. The declined event should be recorded once per reason and cleared on a pass or an update ship. Check that index.rs turns a declined red PR into a ci_failed escalation with a hall adopt --pr hint, and that a notice never names the Delivery office as the fixer for a state it has declined.
