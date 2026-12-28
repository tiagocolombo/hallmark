---
id: L-0240
kind: rule
scope: ["src/commands/next.rs", "src/commands/review.rs"]
lens: correctness
source: ["H-0067/F8"]
status: accepted
used: 0
---
# hall next --role assayer must not hand a review to an actor that hall verdict will refuse, and must not claim the item for it.

Once hall verdict refuses agent actors, a reply from hall next --role assayer that claims an item and names hall verdict as the next command sends a Claude Code session into a GATE_DENIED exit with its lease still held. Check that the actor the lease is taken for is one the verdict gate accepts, or that the reply tells the caller to hand off instead. Falsifiable by running hall next --role assayer under CLAUDECODE=1 without HALL_ACTOR and checking the next field and the lease.
