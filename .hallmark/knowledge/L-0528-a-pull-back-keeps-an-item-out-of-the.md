---
id: L-0528
kind: rule
scope: ["src/builder.rs", "src/event.rs"]
lens: correctness
source: ["H-0142/F2"]
status: accepted
used: 0
---
# A pull-back keeps an item out of the Builder's reach only when its reason says something; an empty or canned reason must not release it to a build.

The Builder treats an item as still the person's after a pull-back only if the reason passes words::says_something, and the fold counts the agent and the person as actors. Without that, a bare pull-back lets the Builder rebuild the item a minute later and send it back to review. Test pull-back with no reason and with a canned reason through the terminal app's own path.
