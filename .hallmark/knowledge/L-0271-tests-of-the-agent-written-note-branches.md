---
id: L-0271
kind: rule
scope: ["tests/words.rs", "tests/delivery.rs"]
lens: evidence
source: ["H-0062/F16"]
status: accepted
used: 0
---
# Tests of the agent-written note branches must set the actor explicitly, because the test environment removes HALL_ACTOR and CLAUDECODE so events are written as the person.

The fake-runner test environment clears HALL_ACTOR and CLAUDECODE, so a ready or propose-ready call in a test is recorded as actor you, and it runs the person's-words path rather than the agent's. A filter such as skipping 'nothing left to confirm' from an agent's ready note therefore passes through the wrong branch unless the test writes the note as the agent. Set the agent actor on the test's journal write, and check that deleting the filter makes the test fail.
