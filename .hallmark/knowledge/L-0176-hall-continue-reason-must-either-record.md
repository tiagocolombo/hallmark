---
id: L-0176
kind: rule
scope: ["src/commands/flow.rs"]
lens: correctness
source: ["H-0062/F5"]
status: accepted
used: 0
---
# hall continue --reason must either record its reason for the next agent run or refuse, in every item state where it is accepted, not only where it releases a hold.

In development, or in checks, review or fixing without a hold, continue opened or replied to a command and dropped the reason with no record. A change to continue's states should check that the reason lands in the words journal for each state it accepts, and that the docs describe that split.
