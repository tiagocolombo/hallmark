---
id: L-0227
kind: rule
scope: ["src/commands/flow.rs"]
lens: correctness
source: ["H-0062/F11", "H-0062/F18", "H-0062/F21", "H-0062/F5"]
status: accepted
used: 0
---
# Every hall command that takes --reason or --note must record it for the next run or refuse, in every state where it replies without an event.

The reason is silently dropped when the item is already in the target state (in development, already in review, or fixing without a hold) and the reply says 'Already in ...' or 'moves on its own'. Check each state a retry, continue, pull-back or ready --note can reach, not only the state that releases a hold. The reply must say the reason was not kept and how to give it; a test should assert that reply and that no words are lost.
