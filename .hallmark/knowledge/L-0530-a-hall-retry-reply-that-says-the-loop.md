---
id: L-0530
kind: rule
scope: ["src/commands/flow.rs"]
lens: correctness
source: ["H-0142/F3", "H-0142/F14"]
status: accepted
used: 0
---
# A hall retry reply that says the loop picks an item up must first check the picker's own gates, such as the Builder's attended check, or it promises a run that never comes.

After two failed Builder runs, retry answered that the loop goes on, but an item a person has opened in a session is never built. The reply must match the picker's conditions, including the Delivery office work that the loop leaves alone. Test the reply for an attended item and for an item with each Delivery office request.
