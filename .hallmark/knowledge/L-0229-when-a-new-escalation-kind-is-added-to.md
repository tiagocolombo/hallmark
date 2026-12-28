---
id: L-0229
kind: rule
scope: ["src/config.rs", "src/notify/mod.rs"]
lens: evidence
source: ["H-0068/F7", "H-0068/F11"]
status: accepted
used: 0
---
# When a new escalation kind is added to the notify route match in config.rs, a test must assert its channels, and the kind needs a label and tag arm in src/notify/mod.rs.

Routing for an escalation kind is a match arm in config.rs, and an arm that is missing sends the kind down the ready route, which by default reaches the desktop only and not the phone. Existing route assertions cover ready and not the new kind, so every test can still pass with the arm deleted. Assert the channels of each escalation kind (such as checks) under a config that sets distinct route channels for it. The kind_label and tags lookups in src/notify/mod.rs also need an arm for the new kind, or the phone notification shows the raw kind name at default priority.
