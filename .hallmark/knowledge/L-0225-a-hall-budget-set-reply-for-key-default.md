---
id: L-0225
kind: rule
scope: ["src/commands/budget.rs"]
lens: correctness
source: ["H-0073/F4"]
status: accepted
used: 0
---
# A hall budget --set reply for key=default must state the value the key returns to, and must print none only for the none or off keywords.

A key whose default is not none, such as review.model or review.timeout, replies with the default value when set to default. Printing none reads as no limit and misleads the user. Pin this with a test that checks the applied reply for each such key.
