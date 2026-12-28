---
id: L-0477
kind: rule
scope: ["src/commands/start.rs", "plugin/skills/hallmark/SKILL.md"]
lens: correctness
source: ["H-0128/F3"]
status: accepted
used: 0
---
# A reply that starts a backlog item must return its request and acceptance criteria, since the starting session has no other copy.

The start command runs in a later session than the one that planned the item, so the request and criteria exist only in the item. A start reply that omits them leaves the agent with a title and nothing to build to. Pin both fields in the reply with a test, and check that the skill tells the agent to build to them.
