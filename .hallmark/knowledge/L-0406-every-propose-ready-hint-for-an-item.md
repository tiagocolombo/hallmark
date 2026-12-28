---
id: L-0406
kind: rule
scope: ["src/commands/mod.rs", "src/hooks.rs", "src/commands/merge.rs", "plugin/skills/hallmark/SKILL.md"]
lens: correctness
source: ["H-0109/F15", "H-0109/F20"]
status: accepted
used: 0
---
# Every propose-ready hint for an item with acceptance criteria must carry --tested, and each hint site (next_for, the merge reply, the session context, the skill) needs its own test.

Once an item has criteria, a hint without --tested leads the agent into a usage refusal, so the flag must follow the criteria check everywhere the hint is printed. Each site has its own mutation risk: reverting one inline string passes unless that site's reply is asserted. Check the next action text and the skill together when a propose-ready hint changes.
