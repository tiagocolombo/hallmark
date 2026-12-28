---
id: L-0350
kind: map
scope: ["src/event.rs", "src/assayer/prompt.rs", "src/hooks.rs", "src/index.rs", "src/commands/status.rs"]
source: ["H-0100"]
status: accepted
used: 0
---
# The escalation diagnosis travels from the reviewer prompt, through Item.escalation, to the inbox, session note and status.

prompt::prepare adds the last-round request when a rejection would escalate. The Verdict fold stores the escalating summary in Item.escalation, and a later non-escalating verdict clears it. The index feeds the inbox entry, the hook's session note reads it from the item, and the status item view reports it. Surfaces that show an escalation should all read that one field.
