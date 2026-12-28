---
id: L-0486
kind: rule
scope: ["src/commands/plan.rs", "src/plans.rs"]
lens: correctness
source: ["H-0131/F2"]
status: accepted
used: 0
---
# Plan replies must check whether a question is answered from the answer record, and suggest only open questions or the re-plan command.

A question answered with hall answer stays in the plan's open list until the answer is read from the index, so the reply keeps calling it open and offers a second answer that fails with ALREADY_ANSWERED. An agent following the next line then asks the person again. Tell it with a test that answers a question, then runs the plan command and asserts the answered question is absent from held and from next.
